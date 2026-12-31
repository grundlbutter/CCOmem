//! Whom Windows lets through to a pipe. tests/pipe.rs holds the pipe's security descriptor
//! as text. Here Windows is asked what that text does.
//!
//! A test is one program and one user, and it made the pipe, so Windows allows it
//! everything. To see what Windows refuses, a test makes a token of its own user that may
//! do less, and acts with it for a moment. Making such a token takes no special right.

mod common;

use ccomem_win_read::{Access, Kind, Owner, PipeServer, StopFlag, MAX_CONNECTIONS};
use common::client::{
    unique_name, Client, GENERIC_READ, GENERIC_WRITE, IDENTIFICATION, READ_CONTROL, RIGHTS,
};
use common::whoami;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_mut, from_ref, null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::{
    CreateRestrictedToken, CreateWellKnownSid, DuplicateTokenEx, GetTokenInformation, RevertToSelf,
    SecurityImpersonation, SetTokenInformation, TokenImpersonation, TokenIntegrityLevel, TokenUser,
    WinBuiltinAdministratorsSid, WinLowLabelSid, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES,
    TOKEN_ADJUST_DEFAULT, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    TOKEN_USER, WELL_KNOWN_SID_TYPE,
};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::CreateNamedPipeW;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, SetThreadToken};

/// A time limit that no passing test reaches.
const SOON: Duration = Duration::from_secs(5);

/// Windows' error code for "access is denied".
const DENIED: u32 = 5;

/// The rights to read from a pipe and nothing else: "synchronize", read data and read
/// attributes.
const READ_ONLY: u32 = 0x0010_0000 | 0x0001 | 0x0080;

/// The rights to write to a pipe and nothing else: "synchronize" and write data.
const WRITE_ONLY: u32 = 0x0010_0000 | 0x0002;

/// In a token, the mark of the group that says at which level a program runs.
/// (`SE_GROUP_INTEGRITY`)
const LEVEL_GROUP: u32 = 0x20;

/// Room for one security identifier, aligned as Windows wants it.
type SidBuffer = [u32; SECURITY_MAX_SID_SIZE as usize / 4];

/// One of the security identifiers that are the same on every PC.
fn well_known(which: WELL_KNOWN_SID_TYPE) -> SidBuffer {
    let mut sid: SidBuffer = [0; SECURITY_MAX_SID_SIZE as usize / 4];
    let mut size = SECURITY_MAX_SID_SIZE;
    // SAFETY: `sid` may be written and is as long, in bytes, as `size` says. The domain
    // may be null for the identifiers asked for here.
    let made = unsafe { CreateWellKnownSid(which, null_mut(), sid.as_mut_ptr().cast(), &mut size) };
    assert_ne!(made, 0, "make a well-known identifier");
    sid
}

/// Takes a handle that Windows just gave out, so that it is closed when dropped.
fn owned(handle: HANDLE) -> OwnedHandle {
    assert!(!handle.is_null());
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    unsafe { OwnedHandle::from_raw_handle(handle) }
}

/// The access token of this test program, opened to read it and to make copies of it.
fn own_token() -> OwnedHandle {
    let mut token = null_mut();
    // SAFETY: the first call only gives the fixed value that means "this process", and
    // `token` is a place for one handle.
    let opened = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY,
            &mut token,
        )
    };
    assert_ne!(opened, 0, "open the test's own token");
    owned(token)
}

/// A copy of a token that a thread can act with.
fn for_a_thread(token: &OwnedHandle) -> OwnedHandle {
    let mut copy = null_mut();
    // SAFETY: the token is open, the security attributes may be null, and `copy` is a place
    // for one handle.
    let copied = unsafe {
        DuplicateTokenEx(
            token.as_raw_handle(),
            TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_ADJUST_DEFAULT,
            null(),
            SecurityImpersonation,
            TokenImpersonation,
            &mut copy,
        )
    };
    assert_ne!(copied, 0, "copy a token");
    owned(copy)
}

/// A token of this test's user that is not let through as that user, nor as an
/// administrator: Windows uses these two identifiers of it only to refuse. What is left are
/// the groups of the user, the signed-in users among them. So Windows treats it as it
/// treats another user of this PC who did not make the pipe.
fn not_the_owner() -> OwnedHandle {
    let own = own_token();
    #[repr(C)]
    struct UserBuffer {
        user: TOKEN_USER,
        _identifier: SidBuffer,
    }
    let mut buffer = UserBuffer {
        user: TOKEN_USER::default(),
        _identifier: [0; SECURITY_MAX_SID_SIZE as usize / 4],
    };
    let mut filled = 0;
    // SAFETY: the token is open. `buffer` may be written, is as long as the length given
    // and is aligned for its fixed part. `filled` is a place for one number.
    let got = unsafe {
        GetTokenInformation(
            own.as_raw_handle(),
            TokenUser,
            from_mut(&mut buffer).cast(),
            size_of::<UserBuffer>() as u32,
            &mut filled,
        )
    };
    assert_ne!(got, 0, "ask for the test's own user");
    let mut administrators = well_known(WinBuiltinAdministratorsSid);
    let refuse_only = [
        SID_AND_ATTRIBUTES {
            Sid: buffer.user.User.Sid,
            Attributes: 0,
        },
        SID_AND_ATTRIBUTES {
            Sid: administrators.as_mut_ptr().cast(),
            Attributes: 0,
        },
    ];
    let mut lesser = null_mut();
    // SAFETY: the token is open. `refuse_only` holds two entries, which is the count given,
    // and each points to an identifier that lives to the end of this function. The other
    // two lists are empty, and `lesser` is a place for one handle.
    let made = unsafe {
        CreateRestrictedToken(
            own.as_raw_handle(),
            0,
            2,
            refuse_only.as_ptr(),
            0,
            null(),
            0,
            null(),
            &mut lesser,
        )
    };
    assert_ne!(made, 0, "make a token that may do less");
    for_a_thread(&owned(lesser))
}

/// A token of this test's user at low level: the level of a program that Windows trusts
/// least, such as a web page's own process in a browser.
fn of_low_level() -> OwnedHandle {
    let token = for_a_thread(&own_token());
    let mut low = well_known(WinLowLabelSid);
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: low.as_mut_ptr().cast(),
            Attributes: LEVEL_GROUP,
        },
    };
    // SAFETY: the token is open and may be changed. `label` is as long as the length given,
    // and the identifier it points to lives to the end of this function.
    let set = unsafe {
        SetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            from_ref(&label).cast(),
            size_of::<TOKEN_MANDATORY_LABEL>() as u32,
        )
    };
    assert_ne!(set, 0, "lower the level of a token");
    token
}

/// While this value lives, the thread that made it acts with a token that may do less
/// than the test itself.
struct ActingWith {
    _token: OwnedHandle,
}

impl ActingWith {
    fn start(token: OwnedHandle) -> ActingWith {
        // SAFETY: a null thread means this thread, and the token is open.
        let set = unsafe { SetThreadToken(null(), token.as_raw_handle()) };
        assert_ne!(set, 0, "act with the token");
        ActingWith { _token: token }
    }
}

impl Drop for ActingWith {
    fn drop(&mut self) {
        // SAFETY: the call takes nothing.
        if unsafe { RevertToSelf() } == 0 {
            // The rest of the test program must not go on with a token it did not start with.
            std::process::abort();
        }
    }
}

/// What Windows answered when a caller tried to open a pipe: 0 when it opened, or else
/// the error code.
fn code(tried: io::Result<Client>) -> u32 {
    match tried {
        Ok(_) => 0,
        Err(error) => error.raw_os_error().unwrap_or(-1) as u32,
    }
}

/// Tries to open a pipe as a caller, once, with these rights.
fn open(name: &str, rights: u32) -> u32 {
    code(Client::open_once(name, rights, Some(IDENTIFICATION)))
}

/// Tries to make one more instance of a pipe that exists, as a program other than the
/// pipe's server would to get callers of its own. Gives back 0 when Windows made the
/// instance, or else the error code.
fn make_instance(name: &str) -> u32 {
    let path: Vec<u16> = format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: `path` is a UTF-16 string that ends with a zero, the security attributes may
    // be null, and the rest are numbers.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            0,
            MAX_CONNECTIONS as u32 + 2,
            0,
            0,
            0,
            null(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        // SAFETY: the call takes nothing.
        return unsafe { GetLastError() };
    }
    // SAFETY: Windows just gave out this handle, and nothing uses it after this line.
    assert_ne!(unsafe { CloseHandle(handle) }, 0);
    0
}

/// A new pipe under a name of its own.
fn server() -> (PipeServer, String) {
    let name = unique_name();
    let server = PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
    (server, name)
}

#[test]
fn the_pipe_s_own_user_gets_generic_write() {
    // The document says that a request for "generic write" is refused, because it holds
    // the right to make an instance of the pipe. That is so between two users. Here both
    // ends are one user, who made the pipe, and the one who made a pipe has full control
    // of it: Windows allows the request. The next test shows the refusal.
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    let mut client =
        Client::open_once(&name, GENERIC_READ | GENERIC_WRITE, Some(IDENTIFICATION)).unwrap();
    let mut connection = server.accept(&stop).unwrap().unwrap();
    assert_eq!(connection.caller().unwrap().pid, std::process::id());
    client.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    connection.write_answer(Kind::Json, b"{}", SOON).unwrap();
    assert_eq!(client.receive().unwrap(), (b'J', b"{}".to_vec()));
    // And the one who made a pipe may make one more instance of it.
    assert_eq!(make_instance(&name), 0);
}

#[test]
fn another_user_gets_no_generic_write() {
    let (mut server, name) = server();
    let acting = ActingWith::start(not_the_owner());
    // Nothing is checked or printed while the thread acts with the lesser token. What was
    // refused does not use up the instance that waits for a caller, so the one try that
    // may be let through comes last.
    let generic_write = open(&name, GENERIC_WRITE);
    let generic_both = open(&name, GENERIC_READ | GENERIC_WRITE);
    let instance = make_instance(&name);
    let as_the_document_says = Client::open_once(&name, RIGHTS, Some(IDENTIFICATION));
    drop(acting);

    assert_eq!(generic_write, DENIED);
    assert_eq!(generic_both, DENIED);
    assert_eq!(instance, DENIED);
    // The rights that the document names are given to the users who are signed in at this
    // PC. A test that a service started, as on a build machine, may not be one of them, and
    // is then refused these rights as well.
    let signed_in = whoami("/groups").contains("\"S-1-5-4\"");
    match as_the_document_says {
        Ok(mut client) => {
            assert!(signed_in, "let through without being signed in");
            // That caller is served like any other.
            let stop = StopFlag::new().unwrap();
            let mut connection = server.accept(&stop).unwrap().unwrap();
            assert_eq!(connection.caller().unwrap().pid, std::process::id());
            client.send(b"info");
            assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
        }
        Err(error) => {
            assert!(!signed_in, "refused though signed in: {error}");
            assert_eq!(error.raw_os_error(), Some(DENIED as i32));
        }
    }
}

#[test]
fn a_program_of_low_level_stays_out() {
    let (_server, name) = server();
    let acting = ActingWith::start(of_low_level());
    let as_the_document_says = open(&name, RIGHTS);
    let read_only = open(&name, READ_ONLY);
    let write_only = open(&name, WRITE_ONLY);
    let descriptor_only = open(&name, READ_CONTROL);
    let instance = make_instance(&name);
    drop(acting);

    // The pipe's label keeps a program of low level from writing and from reading, whoever
    // its user is. Without the label's "no read up", it could read what the pipe gives.
    assert_eq!(as_the_document_says, DENIED);
    assert_eq!(read_only, DENIED);
    assert_eq!(write_only, DENIED);
    assert_eq!(descriptor_only, DENIED);
    assert_eq!(instance, DENIED);
    // The same tries by the test itself, which runs at medium level or above, are let
    // through.
    assert_eq!(open(&name, READ_ONLY), 0);
}
