//! A pipe server for tests of the built app: it stands in for the reader. A
//! released program does not have it.

use crate::{last_error, Error, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES,
};

/// The JSON that answers a request.
type Answers = dyn Fn(&str) -> String + Send + Sync;

/// A server on a pipe of its own. It answers any number of clients, until it
/// is dropped.
pub struct StandInPipe {
    name: String,
    over: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl StandInPipe {
    /// Makes the pipe of this name, which must begin with `ccomem-test-`.
    pub fn start(
        name: &str,
        answers: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> Result<StandInPipe> {
        const CALL: &str = "CreateNamedPipeW";
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        if !name.starts_with("ccomem-test-") || !name.bytes().all(plain) {
            return Err(Error::Input { call: CALL });
        }
        let answers: Arc<Answers> = Arc::new(answers);
        let over = Arc::new(AtomicBool::new(false));
        let clients = Arc::new(AtomicUsize::new(0));
        let mut place = place(name)?;
        let (its_name, its_over) = (name.to_owned(), Arc::clone(&over));
        let its_clients = Arc::clone(&clients);
        let thread = std::thread::spawn(move || loop {
            let came = wait_for_client(&place);
            if its_over.load(Ordering::SeqCst) {
                return;
            }
            // The next place is there before this client is served, so no other finds none.
            let Ok(next) = self::place(&its_name) else {
                return;
            };
            let client = std::mem::replace(&mut place, next);
            if came.is_ok() {
                its_clients.fetch_add(1, Ordering::SeqCst);
                let answers = Arc::clone(&answers);
                std::thread::spawn(move || {
                    let _the_client_has_left = serve(File::from(client), &*answers);
                });
            }
        });
        Ok(StandInPipe {
            name: name.to_owned(),
            over,
            clients,
            thread: Some(thread),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// How many clients there were.
    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::SeqCst)
    }
}

impl Drop for StandInPipe {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // The server waits for a client, so it gets one that leaves at once.
        let woken = File::open(format!(r"\\.\pipe\{}", self.name));
        if let (Ok(_), Some(thread)) = (woken, self.thread.take()) {
            let _it_has_ended = thread.join();
        }
    }
}

/// Makes one place at the pipe, for programs of this PC only.
fn place(name: &str) -> Result<OwnedHandle> {
    let path = format!(r"\\.\pipe\{name}");
    let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `path` ends with a zero, and the pointer to security attributes may be null.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            65536,
            65536,
            0,
            null(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateNamedPipeW"));
    }
    // SAFETY: Windows just gave out this handle, and nothing else holds or closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn wait_for_client(place: &OwnedHandle) -> Result<()> {
    // SAFETY: the pipe is open and was made for calls that wait, so the pointer may be null.
    if unsafe { ConnectNamedPipe(place.as_raw_handle(), null_mut()) } != 0 {
        return Ok(());
    }
    match last_error("ConnectNamedPipe") {
        Error::Windows {
            code: ERROR_PIPE_CONNECTED,
            ..
        } => Ok(()),
        error => Err(error),
    }
}

/// Answers the requests of one client until it leaves.
fn serve(mut client: File, answers: &Answers) -> std::io::Result<()> {
    loop {
        let mut length = [0; 4];
        client.read_exact(&mut length)?;
        // No request is longer than this.
        let mut request = vec![0; u32::from_le_bytes(length).min(4096) as usize];
        client.read_exact(&mut request)?;
        let answer = answers(&String::from_utf8_lossy(&request));
        // The length counts the kind byte: `J`, for JSON.
        let length = u32::try_from(answer.len() + 1).unwrap_or(u32::MAX);
        let mut bytes = length.to_le_bytes().to_vec();
        bytes.push(b'J');
        bytes.extend_from_slice(answer.as_bytes());
        client.write_all(&bytes)?;
    }
}
