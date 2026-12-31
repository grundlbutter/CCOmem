//! Finding, opening and reading a client of the game.

use crate::token::{identifier_text, Token};
use crate::{last_code, last_error, Result, WinError};
use std::ffi::{c_void, OsString};
use std::fmt;
use std::mem::{size_of, size_of_val};
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HMODULE, STILL_ACTIVE,
};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::{VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumProcessModulesEx, K32EnumProcesses, K32GetModuleInformation, LIST_MODULES_ALL,
    MODULEINFO,
};
use windows_sys::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSEnumerateProcessesW, WTSFreeMemory, WTS_CURRENT_SERVER_HANDLE,
    WTS_PROCESS_INFOW,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessId, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_READ,
};

/// The file name of the game's client program. A process is a game client when its image
/// file has this name, in any mix of capital and small letters.
pub const GAME_CLIENT: &str = "ImConquer.exe";

/// The rights a game client is opened with (0x0410): to ask Windows about it, and to read
/// its memory.
pub const ACCESS_QUERY_AND_READ: u32 = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;

/// The rights asked for where Windows refuses the first with "access denied" (0x1010): to
/// ask less about it, and to read its memory.
pub const ACCESS_LIMITED_QUERY_AND_READ: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;

/// The most bytes one read may ask for: 1 MiB.
pub const MAX_READ: usize = 1 << 20;

/// No path in Windows is longer than this many UTF-16 units.
const LONGEST_PATH: u32 = 32768;

/// How many process ids Windows is asked for at once. A PC runs far fewer processes.
const MOST_PROCESS_IDS: usize = 65536;

/// The two sets of rights. The one call that opens a process takes this type and nothing
/// else, so no game client is ever opened with any other right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    QueryAndRead,
    LimitedQueryAndRead,
}

impl Access {
    const fn rights(self) -> u32 {
        match self {
            Access::QueryAndRead => ACCESS_QUERY_AND_READ,
            Access::LimitedQueryAndRead => ACCESS_LIMITED_QUERY_AND_READ,
        }
    }
}

/// A running game client, as the list of processes shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its process id.
    pub pid: u32,
    /// The Windows session it runs in.
    pub session: u32,
    /// The Windows user it runs as, as the text of a security identifier. `None` when Windows
    /// does not say it. It does not tell everybody whose the processes of other users are.
    pub user: Option<String>,
}

/// Why a game client could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// No process has this id, or the process has ended.
    Gone,
    /// A process has this id, and Windows refused to open it. This is what to expect of a
    /// client that runs with more rights than the program that asks.
    AccessDenied,
    /// The process is another program: its image file is not named like the game's client.
    NotAGameClient,
    /// A Windows call failed in another way.
    Other(WinError),
}

impl OpenError {
    /// What the error code of the call that opens a process means.
    fn from_code(code: u32) -> OpenError {
        match code {
            // This is what Windows answers for a process id that no process has.
            ERROR_INVALID_PARAMETER => OpenError::Gone,
            ERROR_ACCESS_DENIED => OpenError::AccessDenied,
            code => OpenError::Other(WinError {
                call: "OpenProcess",
                code,
            }),
        }
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Gone => f.write_str("the process is gone"),
            OpenError::AccessDenied => f.write_str("Windows refused to open the process"),
            OpenError::NotAGameClient => f.write_str("the process is not a game client"),
            OpenError::Other(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for OpenError {}

/// Why bytes could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// More than [`MAX_READ`] bytes were asked for.
    TooLarge,
    /// The process has ended.
    Gone,
    /// Windows could not read every byte of the range.
    Unreadable,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ReadError::TooLarge => "too many bytes were asked for",
            ReadError::Gone => "the process is gone",
            ReadError::Unreadable => "Windows could not read the range",
        })
    }
}

impl std::error::Error for ReadError {}

/// A range of memory in a process. The numbers are as Windows gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// The address of its first byte.
    pub base: u64,
    /// Its length in bytes.
    pub size: u64,
    /// Its state. [`GameProcess::regions`] lists only those in use.
    pub state: u32,
    /// What may be done with its bytes.
    pub protect: u32,
    /// Its type: private, mapped from a file, or part of a program image.
    pub kind: u32,
}

impl Region {
    /// Whether it is in use ("committed").
    pub fn in_use(&self) -> bool {
        self.state == MEM_COMMIT
    }
}

/// The list of processes as Windows gave it. It is freed when the value is dropped.
struct Listed {
    first: *mut WTS_PROCESS_INFOW,
    count: u32,
}

impl Listed {
    /// Asks Windows for the processes of all users. It opens none of them.
    fn now() -> Result<Listed> {
        let mut first = null_mut();
        let mut count = 0;
        // SAFETY: the first number means this PC, and the version is the one that the
        // document of the call names. The last two are places for a pointer and a number.
        let got = unsafe {
            WTSEnumerateProcessesW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut first, &mut count)
        };
        if got == 0 {
            return Err(last_error("WTSEnumerateProcessesW"));
        }
        Ok(Listed { first, count })
    }

    /// The rows of the list.
    fn rows(&self) -> &[WTS_PROCESS_INFOW] {
        if self.first.is_null() {
            return &[];
        }
        // SAFETY: Windows put `count` rows at `first`, and they stay until this value is
        // dropped, which cannot happen while they are borrowed.
        unsafe { std::slice::from_raw_parts(self.first, self.count as usize) }
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        if !self.first.is_null() {
            // SAFETY: Windows gave this pointer out to be freed with this call, and it is
            // freed once.
            unsafe { WTSFreeMemory(self.first.cast()) };
        }
    }
}

/// Every running process whose image file is named like the game's client, with whose it is.
///
/// This only reads Windows' list of processes. It opens none of them.
pub fn clients() -> Result<Vec<Found>> {
    let list = Listed::now()?;
    let mut found = Vec::new();
    for row in list.rows() {
        // SAFETY: the name is a UTF-16 string that ends with a zero. It is part of the list,
        // which is dropped only after this loop.
        if !unsafe { is_named_like_the_game(row.pProcessName) } {
            continue;
        }
        let user = if row.pUserSid.is_null() {
            None
        } else {
            // SAFETY: Windows wrote this identifier, and it is part of the list too.
            unsafe { identifier_text(row.pUserSid) }.ok()
        };
        found.push(Found {
            pid: row.ProcessId,
            session: row.SessionId,
            user,
        });
    }
    Ok(found)
}

/// Whether a name in Windows' list is that of the game's client. It reads no further than
/// one unit after the length of that name.
///
/// # Safety
///
/// `name` is null or leads to a UTF-16 string that ends with a zero.
unsafe fn is_named_like_the_game(name: *const u16) -> bool {
    if name.is_null() {
        return false;
    }
    let mut units = [0; GAME_CLIENT.len() + 1];
    for (at, unit) in units.iter_mut().enumerate() {
        // SAFETY: no unit before this one was the zero at the end, so this one is there.
        *unit = unsafe { *name.add(at) };
        if *unit == 0 {
            break;
        }
    }
    is_game_client(until_zero(&units))
}

/// Whether it is certain that no running process has this id.
///
/// This asks Windows for the ids of all processes and opens none of them. It takes far
/// less time than reading the list that [`clients`] reads.
fn no_process_has(pid: u32) -> Result<bool> {
    let mut ids = vec![0u32; MOST_PROCESS_IDS];
    let mut filled = 0;
    // SAFETY: `ids` may be written and is as long, in bytes, as the length given, and
    // `filled` is a place for one number.
    let listed = unsafe {
        K32EnumProcesses(
            ids.as_mut_ptr(),
            size_of_val(ids.as_slice()) as u32,
            &mut filled,
        )
    };
    if listed == 0 {
        return Err(last_error("K32EnumProcesses"));
    }
    Ok(is_missing(&ids, filled as usize / size_of::<u32>(), pid))
}

/// Whether `pid` is certainly none of the first `count` ids of a list that Windows filled.
///
/// Windows does not say when it had more ids than the list has room for. So a list that
/// came back full may lack some, and then nothing is certain about an id that is not in it.
fn is_missing(ids: &[u32], count: usize, pid: u32) -> bool {
    count < ids.len() && !ids.iter().take(count).any(|&id| id == pid)
}

/// An open game client. It is closed when the value is dropped.
///
/// The handle inside has the rights to ask Windows about the process and to read its
/// memory, and no other right. Any thread may use the value.
#[derive(Debug)]
pub struct GameProcess {
    pid: u32,
    handle: OwnedHandle,
    access: Access,
}

impl GameProcess {
    /// Opens the process with this id, if it is a game client.
    ///
    /// It is opened with [`ACCESS_QUERY_AND_READ`]. Only where Windows refuses that with
    /// "access denied" is [`ACCESS_LIMITED_QUERY_AND_READ`] asked for instead.
    ///
    /// The number must be the id of a process, exactly. Windows itself is less strict about
    /// it and finds a process for some numbers that are no process id. Here such a number
    /// is [`OpenError::Gone`], like every other number that no process has.
    pub fn open(pid: u32) -> std::result::Result<GameProcess, OpenError> {
        // Windows has been seen to leave the two lowest bits of the number out of account:
        // it finds the same process for four numbers, of which one is that process's id.
        // So that Windows opens a process for `pid`, or refuses to, does not say that a
        // process has this id. That is checked in both cases.
        let answer = with_fallback(|access| open_process(pid, access));
        let (handle, access) = match answer.map_err(OpenError::from_code) {
            Ok(opened) => opened,
            // Nothing was opened, so there is no handle to ask. Windows' list of process
            // ids says whether a process has this one.
            Err(OpenError::AccessDenied) if no_process_has(pid).map_err(OpenError::Other)? => {
                return Err(OpenError::Gone);
            }
            Err(error) => return Err(error),
        };
        // A handle cannot change what it stands for, so the handle is asked which process
        // it is.
        let id = process_id(&handle).map_err(OpenError::Other)?;
        if id != pid {
            return Err(OpenError::Gone);
        }
        let process = GameProcess {
            pid: id,
            handle,
            access,
        };
        // Windows may have given the process id to another program since the list of
        // processes was read. So the handle is also asked which program it is.
        let image = process.image_wide();
        // A program that has ended can still be opened while another program holds it, and
        // one that runs can end at any moment. Then it is gone, whatever was answered.
        if !process.alive() {
            return Err(OpenError::Gone);
        }
        let image = image.map_err(OpenError::Other)?;
        if !is_game_client(file_name(&image)) {
            return Err(OpenError::NotAGameClient);
        }
        Ok(process)
    }

    /// Its process id.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The rights it was opened with: [`ACCESS_QUERY_AND_READ`] or
    /// [`ACCESS_LIMITED_QUERY_AND_READ`].
    pub fn access(&self) -> u32 {
        self.access.rights()
    }

    /// The Windows session it runs in.
    pub fn session(&self) -> Result<u32> {
        let mut session = 0;
        // SAFETY: the call takes a number and a place for one number. (While this value
        // holds the process open, Windows gives its id to no other process.)
        let asked = unsafe { ProcessIdToSessionId(self.pid, &mut session) };
        if asked == 0 {
            return Err(last_error("ProcessIdToSessionId"));
        }
        Ok(session)
    }

    /// The Windows user it runs as, as the text of a security identifier.
    pub fn user(&self) -> Result<String> {
        Token::open(self.handle.as_handle())?.user()
    }

    /// Whether it runs with administrator rights.
    pub fn elevated(&self) -> Result<bool> {
        Token::open(self.handle.as_handle())?.elevated()
    }

    /// When it was started, in steps of 100 nanoseconds since the year 1601, as Windows
    /// counts time. A process id is used again after a process has ended; a process id
    /// together with this number is not.
    pub fn created(&self) -> Result<u64> {
        Ok(self.times()?.0)
    }

    /// When it was started and when it ended, as [`GameProcess::created`] counts time.
    /// Windows gives 0 for the end of a process that still runs, but does not promise that.
    fn times(&self) -> Result<(u64, u64)> {
        let mut created = FILETIME::default();
        let (mut ended, mut in_kernel, mut in_user) = (created, created, created);
        // SAFETY: the handle is open, and each of the four is a place for one time.
        let got = unsafe {
            GetProcessTimes(
                self.raw(),
                &mut created,
                &mut ended,
                &mut in_kernel,
                &mut in_user,
            )
        };
        if got == 0 {
            return Err(last_error("GetProcessTimes"));
        }
        let number =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Ok((number(created), number(ended)))
    }

    /// The full path of its image file.
    pub fn image(&self) -> Result<PathBuf> {
        Ok(OsString::from_wide(&self.image_wide()?).into())
    }

    /// Where its own program image lies in its memory: the address of its first byte, and
    /// its length in bytes.
    ///
    /// A process that is only just starting has no list of its modules yet. That is an
    /// error value.
    pub fn main_module(&self) -> Result<(u64, u64)> {
        let mut module: HMODULE = null_mut();
        let mut needed = 0;
        // SAFETY: the handle is open. `module` has room for one module, which is the
        // length given, and `needed` is a place for one number.
        let listed = unsafe {
            K32EnumProcessModulesEx(
                self.raw(),
                &mut module,
                size_of::<HMODULE>() as u32,
                &mut needed,
                LIST_MODULES_ALL,
            )
        };
        if listed == 0 {
            return Err(last_error("K32EnumProcessModulesEx"));
        }
        // The first module in the list is the program itself.
        let mut info = MODULEINFO::default();
        // SAFETY: the handle is open, and `info` is as long as the length given.
        let got = unsafe {
            K32GetModuleInformation(
                self.raw(),
                module,
                &mut info,
                size_of::<MODULEINFO>() as u32,
            )
        };
        if got == 0 {
            return Err(last_error("K32GetModuleInformation"));
        }
        Ok((
            info.lpBaseOfDll as usize as u64,
            u64::from(info.SizeOfImage),
        ))
    }

    /// Whether it still runs.
    ///
    /// Windows tells this by the exit code of the process, and 259 is its code for "still
    /// runs". A process can end with exactly that code. So one with this code and a time at
    /// which it ended has ended, if Windows' list of process ids lacks it as well.
    pub fn alive(&self) -> bool {
        let mut code = 0;
        // SAFETY: the handle is open, and `code` is a place for one number.
        let asked = unsafe { GetExitCodeProcess(self.raw(), &mut code) };
        // A process that cannot be asked is counted as ended.
        if asked == 0 || code != STILL_ACTIVE as u32 {
            return false;
        }
        let has_an_end = self.times().is_ok_and(|(_, ended)| ended != 0);
        !(has_an_end && no_process_has(self.pid) == Ok(true))
    }

    /// Reads `len` bytes at the address `addr`: all of them, or an error. Never a part.
    pub fn read(&self, addr: u64, len: usize) -> std::result::Result<Vec<u8>, ReadError> {
        if len > MAX_READ {
            return Err(ReadError::TooLarge);
        }
        let mut bytes = vec![0; len];
        self.read_into(addr, &mut bytes)?;
        Ok(bytes)
    }

    /// Fills `buf` with the bytes at the address `addr`: all of it, or an error. A `buf`
    /// longer than [`MAX_READ`] is an error. After every error `buf` holds zeros: never a
    /// part of the range, and never what it held before.
    pub fn read_into(&self, addr: u64, buf: &mut [u8]) -> std::result::Result<(), ReadError> {
        let error = if buf.len() > MAX_READ {
            ReadError::TooLarge
        } else if self.copy(addr, buf) {
            return Ok(());
        } else if self.alive() {
            ReadError::Unreadable
        } else {
            ReadError::Gone
        };
        buf.fill(0);
        Err(error)
    }

    /// Its regions of memory that are in use, in the order of their addresses.
    ///
    /// Windows may refuse this to a client that was opened with
    /// [`ACCESS_LIMITED_QUERY_AND_READ`]. That is an error value.
    pub fn regions(&self) -> Result<Vec<Region>> {
        let mut regions = Vec::new();
        self.walk(|region| {
            if region.in_use() {
                regions.push(region);
            }
            ControlFlow::Continue(())
        })?;
        Ok(regions)
    }

    /// Gives `each` the regions of its whole address space one by one, in the order of
    /// their addresses, also those that are not in use. `each` can end the walk: a process
    /// may have any number of regions. Windows may refuse this as it may refuse
    /// [`GameProcess::regions`].
    pub fn walk(&self, mut each: impl FnMut(Region) -> ControlFlow<()>) -> Result<()> {
        let mut at: usize = 0;
        loop {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: the handle is open, and `info` is as long as the length given. `at`
            // is an address in the other process: Windows looks it up, and this program
            // never uses it as a pointer of its own.
            let filled = unsafe {
                VirtualQueryEx(
                    self.raw(),
                    at as *const c_void,
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if filled == 0 {
                return match last_code() {
                    // This is what Windows answers above the last address a program can
                    // use: the walk is complete.
                    ERROR_INVALID_PARAMETER => Ok(()),
                    code => Err(WinError {
                        call: "VirtualQueryEx",
                        code,
                    }),
                };
            }
            let base = info.BaseAddress as usize;
            let region = Region {
                base: base as u64,
                size: info.RegionSize as u64,
                state: info.State,
                protect: info.Protect,
                kind: info.Type,
            };
            if each(region).is_break() {
                return Ok(());
            }
            // The next region starts where this one ends. An end that does not lie
            // further on would mean the walk no longer moves: it stops there.
            match base.checked_add(info.RegionSize) {
                Some(next) if next > at => at = next,
                _ => return Ok(()),
            }
        }
    }

    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    /// The full path of the image file, in UTF-16 as Windows gives it.
    fn image_wide(&self) -> Result<Vec<u16>> {
        let mut path = vec![0; LONGEST_PATH as usize];
        let mut len = LONGEST_PATH;
        // SAFETY: the handle is open, `path` has room for `len` units, and `len` is a
        // place for one number.
        let got = unsafe {
            QueryFullProcessImageNameW(self.raw(), PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len)
        };
        if got == 0 {
            return Err(last_error("QueryFullProcessImageNameW"));
        }
        path.truncate(len as usize);
        Ok(path)
    }

    /// Asks Windows to copy the bytes at `addr` into `buf`. True when it copied all of
    /// them. An empty `buf` is copied when the process still runs.
    fn copy(&self, addr: u64, buf: &mut [u8]) -> bool {
        if buf.is_empty() {
            return self.alive();
        }
        // The range must be one that exists: its end must not lie past the last address.
        let Some(start) = usize::try_from(addr)
            .ok()
            .filter(|start| start.checked_add(buf.len()).is_some())
        else {
            return false;
        };
        let mut copied = 0;
        // SAFETY: the handle is open, `buf` may be written and has the length given, and
        // `copied` is a place for one number. `start` is an address in the other process:
        // Windows checks it, and this program never uses it as a pointer of its own.
        let all = unsafe {
            ReadProcessMemory(
                self.raw(),
                start as *const c_void,
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut copied,
            )
        };
        all != 0 && copied == buf.len()
    }
}

/// The one place where a process is opened.
fn open_process(pid: u32, access: Access) -> std::result::Result<OwnedHandle, u32> {
    // SAFETY: the call takes three numbers and no memory.
    let handle = unsafe { OpenProcess(access.rights(), 0, pid) };
    if handle.is_null() {
        return Err(last_code());
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it, so this value
    // alone closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The id of the process that an open handle stands for.
fn process_id(process: &OwnedHandle) -> Result<u32> {
    // SAFETY: the handle is open for as long as it is borrowed, and the call takes
    // nothing else.
    let id = unsafe { GetProcessId(process.as_raw_handle()) };
    // The call answers 0 when it failed. No process that can be opened has that id.
    if id == 0 {
        return Err(last_error("GetProcessId"));
    }
    Ok(id)
}

/// Asks for the first set of rights and, only where Windows answers that with "access
/// denied", for the second. Gives back what was opened and with which rights, or the error
/// code of the last try.
fn with_fallback<T>(
    mut open: impl FnMut(Access) -> std::result::Result<T, u32>,
) -> std::result::Result<(T, Access), u32> {
    let mut access = Access::QueryAndRead;
    let mut opened = open(access);
    if matches!(opened, Err(ERROR_ACCESS_DENIED)) {
        access = Access::LimitedQueryAndRead;
        opened = open(access);
    }
    opened.map(|opened| (opened, access))
}

/// Whether a file name is the game client's, in any mix of capital and small letters.
fn is_game_client(file_name: &[u16]) -> bool {
    file_name.len() == GAME_CLIENT.len()
        && file_name
            .iter()
            .zip(GAME_CLIENT.bytes())
            .all(|(&unit, letter)| {
                u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&letter))
            })
}

/// The part of a path after its last separator: the file name.
fn file_name(path: &[u16]) -> &[u16] {
    let separator = |unit: &u16| *unit == u16::from(b'\\') || *unit == u16::from(b'/');
    path.rsplit(separator).next().unwrap_or(path)
}

/// The units before the first zero, or all of them when there is none.
fn until_zero(text: &[u16]) -> &[u16] {
    text.split(|unit| *unit == 0).next().unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Runs `with_fallback` over a list of answers. Gives back its result, and the rights
    /// each try asked for.
    fn tries(
        answers: &[std::result::Result<(), u32>],
    ) -> (std::result::Result<u32, u32>, Vec<u32>) {
        let mut asked = Vec::new();
        let result = with_fallback(|access| {
            asked.push(access.rights());
            answers[asked.len() - 1]
        });
        (result.map(|((), access)| access.rights()), asked)
    }

    #[test]
    fn the_first_rights_are_asked_for_first() {
        assert_eq!(tries(&[Ok(())]), (Ok(0x0410), vec![0x0410]));
    }

    #[test]
    fn access_denied_leads_to_a_second_try() {
        let denied = Err(ERROR_ACCESS_DENIED);
        assert_eq!(tries(&[denied, Ok(())]), (Ok(0x1010), vec![0x0410, 0x1010]));
        // There is no third try.
        assert_eq!(
            tries(&[denied, denied]),
            (Err(ERROR_ACCESS_DENIED), vec![0x0410, 0x1010])
        );
        assert_eq!(
            tries(&[denied, Err(ERROR_INVALID_PARAMETER)]),
            (Err(ERROR_INVALID_PARAMETER), vec![0x0410, 0x1010])
        );
    }

    #[test]
    fn no_other_error_leads_to_a_second_try() {
        for code in [0, 1, 6, ERROR_INVALID_PARAMETER, 299, u32::MAX] {
            assert_eq!(tries(&[Err(code)]), (Err(code), vec![0x0410]), "{code}");
        }
    }

    #[test]
    fn there_are_two_sets_of_rights() {
        // Written out, so that a third one would not compile without a change here.
        let rights = |access| match access {
            Access::QueryAndRead => 0x0410,
            Access::LimitedQueryAndRead => 0x1010,
        };
        for access in [Access::QueryAndRead, Access::LimitedQueryAndRead] {
            assert_eq!(access.rights(), rights(access));
        }
    }

    #[test]
    fn an_error_code_of_opening_has_a_meaning() {
        assert_eq!(
            OpenError::from_code(ERROR_INVALID_PARAMETER),
            OpenError::Gone
        );
        assert_eq!(
            OpenError::from_code(ERROR_ACCESS_DENIED),
            OpenError::AccessDenied
        );
        assert_eq!(
            OpenError::from_code(6),
            OpenError::Other(WinError {
                call: "OpenProcess",
                code: 6
            })
        );
    }

    #[test]
    fn a_handle_says_which_process_it_is() {
        // This test's own process, opened with each of the two sets of rights.
        let own = std::process::id();
        for access in [Access::QueryAndRead, Access::LimitedQueryAndRead] {
            let handle = open_process(own, access).unwrap();
            assert_eq!(process_id(&handle), Ok(own), "{access:?}");
        }
    }

    #[test]
    fn only_a_running_process_is_in_the_list() {
        assert_eq!(no_process_has(std::process::id()), Ok(false));
        assert_eq!(no_process_has(u32::MAX - 3), Ok(true));
    }

    #[test]
    fn only_a_whole_list_lacks_an_id() {
        // Windows filled three of the four places, so it had no more ids than these.
        assert!(is_missing(&[4, 8, 12, 16], 3, 20));
        assert!(!is_missing(&[4, 8, 12, 16], 3, 4));
        assert!(!is_missing(&[4, 8, 12, 16], 3, 12));
        // What lies after the places that Windows filled is not an id.
        assert!(is_missing(&[4, 8, 12, 16], 3, 16));
        assert!(is_missing(&[4, 8, 12, 0], 3, 0));
        // A list that came back full may lack ids. Nothing is certain then, except about
        // an id that is in it.
        assert!(!is_missing(&[4, 8, 12, 16], 4, 20));
        assert!(!is_missing(&[4, 8, 12, 16], 4, 8));
        // Windows never says it filled more places than there are. If it did, nothing
        // would be certain either.
        assert!(!is_missing(&[4, 8], 3, 20));
        assert!(!is_missing(&[], 0, 4));
        // A list with nothing in it and room to spare lacks every id.
        assert!(is_missing(&[0, 0], 0, 4));
    }

    #[test]
    fn a_game_client_is_known_by_its_name() {
        for name in [
            "ImConquer.exe",
            "imconquer.exe",
            "IMCONQUER.EXE",
            "iMcONQUER.eXE",
        ] {
            assert!(is_game_client(&wide(name)), "{name}");
        }
        for name in [
            "",
            "ImConquer",
            "ImConquer.ex",
            "ImConquer.exe ",
            " ImConquer.exe",
            "ImConquer.exe.exe",
            "NotImConquer.exe",
            "ImConquer2.exe",
            "ImConquer_exe",
            // Letters that only look like, or fold to, the ones in the name.
            "\u{0131}mConquer.exe",
            "\u{0130}mConquer.exe",
            "ImConquer.e\u{0445}e",
            "\u{ff29}mConquer.exe",
        ] {
            assert!(!is_game_client(&wide(name)), "{name}");
        }
        // A unit that is the letter plus a multiple of 256 is another letter.
        let mut name = wide("ImConquer.exe");
        name[0] += 256;
        assert!(!is_game_client(&name));
    }

    #[test]
    fn the_file_name_ends_a_path() {
        let name = wide("ImConquer.exe");
        for path in [
            "ImConquer.exe",
            "\\ImConquer.exe",
            "D:\\Games\\Conquer\\ImConquer.exe",
            "D:/Games/Conquer/ImConquer.exe",
            "D:\\Games/Conquer\\ImConquer.exe",
            "\\\\?\\D:\\Games\\ImConquer.exe",
            "D:\\NotImConquer.exe\\ImConquer.exe",
        ] {
            assert_eq!(file_name(&wide(path)), name, "{path}");
        }
        assert_eq!(
            file_name(&wide("D:\\ImConquer.exe\\Other.exe")),
            wide("Other.exe")
        );
        assert_eq!(file_name(&wide("D:\\Games\\")), wide(""));
        assert_eq!(file_name(&wide("")), wide(""));
    }

    #[test]
    fn a_name_ends_at_its_first_zero() {
        let mut name = wide("ImConquer.exe");
        name.extend([0, u16::from(b'x'), 0, 0]);
        assert_eq!(until_zero(&name), wide("ImConquer.exe"));
        assert_eq!(until_zero(&wide("ImConquer.exe")), wide("ImConquer.exe"));
        assert_eq!(until_zero(&[0, 1]), wide(""));
        assert_eq!(until_zero(&[]), wide(""));
    }

    #[test]
    fn errors_say_what_happened() {
        assert_eq!(OpenError::Gone.to_string(), "the process is gone");
        assert_eq!(
            OpenError::Other(WinError {
                call: "OpenProcess",
                code: 6
            })
            .to_string(),
            "OpenProcess failed with Windows error 6"
        );
        assert_eq!(ReadError::Gone.to_string(), "the process is gone");
        assert_ne!(
            ReadError::TooLarge.to_string(),
            ReadError::Unreadable.to_string()
        );
        assert_ne!(
            OpenError::AccessDenied.to_string(),
            OpenError::NotAGameClient.to_string()
        );
    }
}
