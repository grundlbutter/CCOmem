//! What the tests of this crate share: a caller for a pipe, and a server that runs on a
//! thread of its own for as long as a test wants it.

// Each test file uses a part of this.
#![allow(dead_code)]

#[path = "../../../../tools/pipeclient/client.rs"]
pub mod client;

use ccomem_reader::request::Request;
use ccomem_reader::{serve_with, Answer, Handler, Limits};
use ccomem_win_read::{Access, Caller, Owner, PipeError, PipeServer, StopFlag};
use client::{unique_name, Client};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// A time limit that no passing test reaches. What must happen at once is given this long,
/// so that a slow PC does not fail a test.
pub const SOON: Duration = Duration::from_secs(5);

/// A time limit that a test lets pass.
pub const SHORT: Duration = Duration::from_millis(300);

/// Time limits for a test that lets none of them pass, but for the last one: after a last
/// answer the server hangs up when the caller has closed their end, or else after this time.
pub fn limits() -> Limits {
    Limits {
        idle: SOON,
        answer: SOON,
        close: Duration::from_millis(500),
    }
}

/// A handler that is a function.
pub struct With<F>(pub F);

impl<F: Fn(&Caller, &Request) -> Answer + Sync> Handler for With<F> {
    fn handle(&self, caller: &Caller, request: &Request) -> Answer {
        (self.0)(caller, request)
    }
}

/// A pipe that is served on a thread of its own. Dropping this stops the server and waits
/// for its thread, also when a test fails.
pub struct Served {
    /// The name of the pipe.
    pub name: String,
    stop: StopFlag,
    thread: Option<JoinHandle<Result<(), PipeError>>>,
}

impl Served {
    /// Makes a pipe under a name of its own and serves it with this handler.
    pub fn start<H: Handler + Send + Sync + 'static>(handler: Arc<H>, limits: Limits) -> Served {
        let name = unique_name();
        let server =
            PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
        let stop = StopFlag::new().unwrap();
        let thread = {
            let stop = stop.clone();
            thread::spawn(move || serve_with(server, handler.as_ref(), &stop, limits))
        };
        Served {
            name,
            stop,
            thread: Some(thread),
        }
    }

    /// A new caller of the pipe, opened as the document says.
    pub fn connect(&self) -> Client {
        Client::open(&self.name)
    }

    /// Sets the stop flag and waits for the server. Gives back what it returned, and how
    /// long it took to return.
    pub fn stop(mut self) -> (Result<(), PipeError>, Duration) {
        let started = Instant::now();
        self.stop.set().unwrap();
        let thread = self.thread.take().unwrap();
        let result = thread.join().unwrap();
        (result, started.elapsed())
    }

    /// Whether the server has returned by itself.
    pub fn has_ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            // Nothing is checked here: this may run while a failed test unwinds.
            let _ = self.stop.set();
            let _ = thread.join();
        }
    }
}
