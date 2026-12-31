//! Serving the callers of a pipe.
//!
//! Each caller gets a thread of their own, which reads their requests one after another
//! and writes one answer for each. What the answer to a request is, a [`Handler`] says.
//! This file only keeps the rules of the connection: who is let through to the handler,
//! how many callers at once, how long a caller may take, and when a connection ends.

use crate::json::{self, ErrorWord, Json};
use crate::request::{parse, Request};
use ccomem_win_read::{Caller, Connection, Kind, PipeError, PipeServer, StopFlag, MAX_CONNECTIONS};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

/// What a handler gives back for a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// A JSON value. An error is one of these: see [`Answer::error`].
    Json(Json),
    /// Bytes as they are. Only the raw pipe gives such an answer.
    Bytes(Vec<u8>),
}

impl Answer {
    /// The error answer with this word. The message is for a person to read. Give it
    /// fixed words: never text that came from a pipe or from a process's memory.
    pub fn error(word: ErrorWord, msg: &str) -> Answer {
        Answer::Json(json::error(word, msg))
    }
}

/// What answers the requests of a pipe.
///
/// It is asked from many threads at once, one for each caller.
pub trait Handler: Sync {
    /// The answer to one request.
    ///
    /// `caller` is who Windows says is at the other end, and nothing in it comes from the
    /// caller. `request` is what they sent, with every rule of its text checked. Whether
    /// this caller may have what they ask for is for the handler to decide.
    fn handle(&self, caller: &Caller, request: &Request) -> Answer;
}

/// The time limits of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long the server waits for a request. A caller that sends nothing for this long,
    /// or has not sent the whole of a request by then, is hung up on.
    pub idle: Duration,
    /// How long a caller may take to take an answer. One that does not read is hung up on.
    pub answer: Duration,
    /// After a last answer, the server waits for the caller to close their end, so that
    /// the answer is not lost on its way. This is the longest it waits.
    pub close: Duration,
}

/// The limits of `docs/LOCAL-API.md`: 5 minutes for a request and 10 seconds for an answer.
/// The document does not say how long a caller has to take a last answer: here 2 seconds.
impl Default for Limits {
    fn default() -> Limits {
        Limits {
            idle: Duration::from_secs(5 * 60),
            answer: Duration::from_secs(10),
            close: Duration::from_secs(2),
        }
    }
}

/// Serves the callers of a pipe, with the time limits of the document, until the stop flag
/// is set. See [`serve_with`].
pub fn serve<H: Handler + ?Sized>(
    server: PipeServer,
    handler: &H,
    stop: &StopFlag,
) -> Result<(), PipeError> {
    serve_with(server, handler, stop, Limits::default())
}

/// Serves the callers of a pipe until the stop flag is set.
///
/// This comes back only when every connection has ended and the pipe is gone. Until then:
///
/// - A caller that Windows cannot name is hung up on. The handler never sees them.
/// - Each other caller gets a thread of their own, up to [`MAX_CONNECTIONS`] at once. One
///   more is told `busy` and hung up on.
/// - A request that cannot be read gets its error answer, and then the connection ends.
///   So does a request longer than a request may be.
/// - A caller that takes too long to send a request or to take an answer, or sends a part
///   of a request and leaves, is hung up on without an answer.
///
/// If waiting for a caller fails, the server cannot go on. It then sets the stop flag
/// itself, so that its connections end as well, and gives back the error.
pub fn serve_with<H: Handler + ?Sized>(
    mut server: PipeServer,
    handler: &H,
    stop: &StopFlag,
    limits: Limits,
) -> Result<(), PipeError> {
    let limits = &limits;
    let taken = AtomicUsize::new(0);
    thread::scope(|scope| loop {
        let connection = match server.accept(stop) {
            Ok(Some(connection)) => connection,
            Ok(None) => return Ok(()),
            Err(error) => {
                // If the flag cannot be set either, the connections go on until their
                // callers leave. There is nothing more to do about that here.
                let _ = stop.set();
                return Err(error);
            }
        };
        // Dropping a connection hangs up.
        let Ok(caller) = connection.caller() else {
            continue;
        };
        let Some(place) = Place::take(&taken) else {
            let busy = Answer::error(ErrorWord::Busy, "all 32 connections are in use");
            last_answer(connection, busy, limits);
            continue;
        };
        // If Windows has no thread to give, the connection is dropped with what was to
        // run on it: that caller is hung up on, and the server goes on.
        let _ = thread::Builder::new().spawn_scoped(scope, move || {
            let _place = place;
            converse(connection, &caller, handler, limits);
        });
    })
}

/// One of the places for a connection that is served. Dropping it frees the place.
struct Place<'a>(&'a AtomicUsize);

impl Place<'_> {
    /// Takes a place, if one is free.
    fn take(taken: &AtomicUsize) -> Option<Place<'_>> {
        let mut now = taken.load(Ordering::SeqCst);
        // The count is raised only from the value it was seen at, so two threads that ask
        // at once cannot both take the last place.
        while now < MAX_CONNECTIONS {
            match taken.compare_exchange_weak(now, now + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(Place(taken)),
                Err(changed) => now = changed,
            }
        }
        None
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Serves one caller until their connection ends.
fn converse<H: Handler + ?Sized>(
    mut connection: Connection,
    caller: &Caller,
    handler: &H,
    limits: &Limits,
) {
    loop {
        let request = match connection.read_request(limits.idle) {
            Ok(Some(request)) => request,
            Err(PipeError::TooLarge) => {
                let too_large =
                    Answer::error(ErrorWord::TooLarge, "a request is at most 4096 bytes");
                return last_answer(connection, too_large, limits);
            }
            // The caller left, or sent a part of a request, or nothing for too long. Or the
            // server stops. Nobody waits for an answer.
            Ok(None) | Err(_) => return,
        };
        let answer = match parse(&request) {
            Ok(request) => handler.handle(caller, &request),
            Err(bad) => return last_answer(connection, Answer::error(bad.word, bad.msg), limits),
        };
        if send(&mut connection, answer, limits).is_err() {
            return;
        }
    }
}

/// Writes one answer. An answer that is too large to be sent becomes an error answer that
/// says so.
fn send(connection: &mut Connection, answer: Answer, limits: &Limits) -> Result<(), PipeError> {
    let (kind, payload) = match answer {
        Answer::Json(json) => (Kind::Json, json.to_string().into_bytes()),
        Answer::Bytes(bytes) => (Kind::Bytes, bytes),
    };
    match connection.write_answer(kind, &payload, limits.answer) {
        Err(PipeError::TooLarge) => {
            let too_large = json::error(ErrorWord::TooLarge, "the answer is larger than 8 MiB");
            let payload = too_large.to_string().into_bytes();
            connection.write_answer(Kind::Json, &payload, limits.answer)
        }
        written => written,
    }
}

/// Writes the last answer of a connection and ends it.
fn last_answer(mut connection: Connection, answer: Answer, limits: &Limits) {
    if send(&mut connection, answer, limits).is_ok() {
        connection.end(limits.close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_32_places() {
        let taken = AtomicUsize::new(0);
        let mut places: Vec<Place<'_>> = (0..MAX_CONNECTIONS)
            .map(|_| Place::take(&taken).unwrap())
            .collect();
        assert_eq!(places.len(), 32);
        assert!(Place::take(&taken).is_none());
        assert!(Place::take(&taken).is_none());
        // A place that is given back can be taken again, and only that one.
        places.pop();
        places.push(Place::take(&taken).unwrap());
        assert!(Place::take(&taken).is_none());
        drop(places);
        assert_eq!(taken.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn threads_that_ask_at_once_get_32_places() {
        let taken = AtomicUsize::new(0);
        let got: usize = thread::scope(|scope| {
            let askers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let places: Vec<Place<'_>> =
                            (0..100).filter_map(|_| Place::take(&taken)).collect();
                        // Kept until every thread has asked, and then given back by nobody:
                        // a place that is forgotten stays taken.
                        let count = places.len();
                        places.into_iter().for_each(std::mem::forget);
                        count
                    })
                })
                .collect();
            askers.into_iter().map(|asker| asker.join().unwrap()).sum()
        });
        assert_eq!(got, MAX_CONNECTIONS);
        assert_eq!(taken.load(Ordering::SeqCst), MAX_CONNECTIONS);
    }
}
