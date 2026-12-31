//! Serving the callers of a pipe.
//!
//! Each caller gets a thread of their own, which reads their requests one after another
//! and writes one answer for each. What the answer to a request is, a [`Handler`] says.
//! This file only keeps the rules of the connection: who is let through to the handler,
//! how many callers at once, how long a caller may take, and when a connection ends.

use crate::json::{self, ErrorWord, Json};
use crate::request::{parse, Request};
use crate::world::lock;
use ccomem_core::mem::Wiped;
use ccomem_win_read::{Caller, Connection, Kind, PipeError, PipeServer, StopFlag, MAX_CONNECTIONS};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// What a handler gives back for a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// A JSON value. An error is one of these: see [`Answer::error`].
    Json(Json),
    /// Bytes as they are. Only the raw pipe gives such an answer. They are from a game
    /// client's memory, so they are wiped when they were sent.
    Bytes(Wiped),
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
    /// A caller who will be served has connected.
    fn came(&self, _caller: &Caller) {}

    /// The connection of a caller who had come has ended. For each time that a caller came
    /// this is called once.
    fn left(&self, _caller: &Caller) {}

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
///   more is told `busy` and hung up on. That caller holds up nobody for whom there is a
///   place.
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
    let room = &Room::default();
    thread::scope(|scope| loop {
        room.wait();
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
        let place = room.enter();
        // If Windows has no thread to give, the connection is dropped with what was to
        // run on it: that caller is hung up on, and the server goes on.
        let _ = thread::Builder::new().spawn_scoped(scope, move || {
            // The place is free only when the connection has ended.
            let place = place;
            if place.served {
                let _visit = Visit::new(handler, &caller);
                converse(connection, &caller, handler, limits);
            } else {
                let busy = Answer::error(ErrorWord::Busy, "all 32 connections are in use");
                last_answer(connection, busy, limits);
            }
        });
    })
}

/// The connections that are open. Windows has room for [`MAX_CONNECTIONS`] and one more
/// beside the one that waits for the next caller.
#[derive(Default)]
struct Room {
    open: Mutex<Open>,
    left: Condvar,
}

#[derive(Default)]
struct Open {
    /// Those that are served: at most [`MAX_CONNECTIONS`].
    served: usize,
    /// Those that are told `busy`.
    turned_away: usize,
}

impl Room {
    /// Waits until Windows has room for a further caller, whoever leaves first.
    fn wait(&self) {
        let mut open = lock(&self.open);
        while open.served + open.turned_away > MAX_CONNECTIONS {
            open = self.left.wait(open).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Counts a new connection in. It is served if a place is free.
    fn enter(&self) -> Place<'_> {
        let mut open = lock(&self.open);
        let served = open.served < MAX_CONNECTIONS;
        if served {
            open.served += 1;
        } else {
            open.turned_away += 1;
        }
        Place { room: self, served }
    }
}

/// The place of an open connection. Dropping it frees the place.
struct Place<'a> {
    room: &'a Room,
    served: bool,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut open = lock(&self.room.open);
        if self.served {
            open.served -= 1;
        } else {
            open.turned_away -= 1;
        }
        self.room.left.notify_all();
    }
}

/// Tells the handler that a caller came, and when it is dropped, that they left.
struct Visit<'a, H: Handler + ?Sized> {
    handler: &'a H,
    caller: &'a Caller,
}

impl<'a, H: Handler + ?Sized> Visit<'a, H> {
    fn new(handler: &'a H, caller: &'a Caller) -> Visit<'a, H> {
        handler.came(caller);
        Visit { handler, caller }
    }
}

impl<H: Handler + ?Sized> Drop for Visit<'_, H> {
    fn drop(&mut self) {
        self.handler.left(self.caller);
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
        Answer::Json(json) => (Kind::Json, json.to_string().into_bytes().into()),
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

    fn counts(room: &Room) -> (usize, usize) {
        let open = lock(&room.open);
        (open.served, open.turned_away)
    }

    #[test]
    fn there_are_32_places() {
        let room = Room::default();
        let mut places: Vec<Place<'_>> = (0..MAX_CONNECTIONS).map(|_| room.enter()).collect();
        assert_eq!(places.len(), 32);
        assert!(places.iter().all(|place| place.served));
        let one_more = room.enter();
        assert!(!one_more.served);
        assert_eq!(counts(&room), (32, 1));
        // A place that is given back can be taken again, and only that one.
        places.pop();
        room.wait();
        places.push(room.enter());
        assert!(places.iter().all(|place| place.served));
        drop(one_more);
        room.wait();
        assert!(!room.enter().served);
        drop(places);
        assert_eq!(counts(&room), (0, 0));
    }

    #[test]
    fn threads_that_ask_at_once_get_32_places() {
        let room = Room::default();
        let got: usize = thread::scope(|scope| {
            let askers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let places: Vec<Place<'_>> = (0..100).map(|_| room.enter()).collect();
                        let count = places.iter().filter(|place| place.served).count();
                        // Given back by nobody: a place that is forgotten stays taken.
                        places.into_iter().for_each(std::mem::forget);
                        count
                    })
                })
                .collect();
            askers.into_iter().map(|asker| asker.join().unwrap()).sum()
        });
        assert_eq!(got, MAX_CONNECTIONS);
        assert_eq!(counts(&room), (MAX_CONNECTIONS, 800 - MAX_CONNECTIONS));
    }
}
