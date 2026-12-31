//! Finding, opening and reading a client of the game.

use crate::token::Token;
use crate::{last_code, last_error, Result, WinError};
use std::ffi::{c_void, OsString};
use std::fmt;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME, HANDLE, HMODULE,
    INVALID_HANDLE_VALUE, STILL_ACTIVE,
};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::{VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumProcessModulesEx, K32GetModuleInformation, LIST_MODULES_ALL, MODULEINFO,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// Its process id.
    pub pid: u32,
}

/// Why a game client could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// No process has this id, or the process has ended.
    Gone,
    /// Windows refused. This is what to expect of a client that runs with more rights than
    /// the program that asks.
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
    /// Its state. Only regions that are in use ("committed") are listed.
    pub state: u32,
    /// What may be done with its bytes.
    pub protect: u32,
    /// Its type: private, mapped from a file, or part of a program image.
    pub kind: u32,
}

/// Every running process whose image file is named like the game's client.
///
/// This only reads Windows' list of processes. It opens none of them.
pub fn clients() -> Result<Vec<Found>> {
    // SAFETY: the call takes two numbers and no memory.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if list == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateToolhelp32Snapshot"));
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it, so this value
    // alone closes it.
    let list = unsafe { OwnedHandle::from_raw_handle(list) };

    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    let mut call = "Process32FirstW";
    // SAFETY: the list is open, and `entry` is one entry whose first field says its size.
    let mut more = unsafe { Process32FirstW(list.as_raw_handle(), &mut entry) };
    while more != 0 {
        if is_game_client(until_zero(&entry.szExeFile)) {
            found.push(Found {
                pid: entry.th32ProcessID,
            });
        }
        call = "Process32NextW";
        // SAFETY: as for the first entry.
        more = unsafe { Process32NextW(list.as_raw_handle(), &mut entry) };
    }
    // The list ends with this error code. Any other means it was not read to its end.
    match last_code() {
        ERROR_NO_MORE_FILES => Ok(found),
        code => Err(WinError { call, code }),
    }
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
    pub fn open(pid: u32) -> std::result::Result<GameProcess, OpenError> {
        let (handle, access) =
            with_fallback(|access| open_process(pid, access)).map_err(OpenError::from_code)?;
        let process = GameProcess {
            pid,
            handle,
            access,
        };
        // Windows may have given the process id to another program since the list of
        // processes was read. A handle cannot change what it stands for, so the handle is
        // asked which program it is.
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

    /// When it was started, in steps of 100 nanoseconds since the year 1601, as Windows
    /// counts time. A process id is used again after a process has ended; a process id
    /// together with this number is not.
    pub fn created(&self) -> Result<u64> {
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
        Ok(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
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
    pub fn alive(&self) -> bool {
        let mut code = 0;
        // SAFETY: the handle is open, and `code` is a place for one number.
        let asked = unsafe { GetExitCodeProcess(self.raw(), &mut code) };
        // A process that cannot be asked is counted as ended.
        asked != 0 && code == STILL_ACTIVE as u32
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

    /// Fills `buf` with the bytes at the address `addr`: all of it, or an error. After an
    /// error `buf` holds zeros, never a part of the range.
    pub fn read_into(&self, addr: u64, buf: &mut [u8]) -> std::result::Result<(), ReadError> {
        if buf.len() > MAX_READ {
            return Err(ReadError::TooLarge);
        }
        if self.copy(addr, buf) {
            return Ok(());
        }
        buf.fill(0);
        if self.alive() {
            Err(ReadError::Unreadable)
        } else {
            Err(ReadError::Gone)
        }
    }

    /// Its regions of memory that are in use, in the order of their addresses.
    ///
    /// Windows may refuse this to a client that was opened with
    /// [`ACCESS_LIMITED_QUERY_AND_READ`]. That is an error value.
    pub fn regions(&self) -> Result<Vec<Region>> {
        let mut regions = Vec::new();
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
                    ERROR_INVALID_PARAMETER => Ok(regions),
                    code => Err(WinError {
                        call: "VirtualQueryEx",
                        code,
                    }),
                };
            }
            let base = info.BaseAddress as usize;
            if info.State == MEM_COMMIT {
                regions.push(Region {
                    base: base as u64,
                    size: info.RegionSize as u64,
                    state: info.State,
                    protect: info.Protect,
                    kind: info.Type,
                });
            }
            // The next region starts where this one ends. An end that does not lie
            // further on would mean the walk no longer moves: it stops there.
            match base.checked_add(info.RegionSize) {
                Some(next) if next > at => at = next,
                _ => return Ok(regions),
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
