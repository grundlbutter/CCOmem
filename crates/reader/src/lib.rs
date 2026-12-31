//! The logic of the CCOmem reader: the program that reads a person's own game clients and
//! answers other programs on the same PC.
//!
//! This crate makes no Windows call. Those are in `ccomem-win-read`, each behind a safe
//! function. Here is what a caller on a pipe may ask and how it is answered: reading a
//! request ([`request`]), writing JSON ([`json`]), and serving the callers of a pipe, each
//! on a thread of their own ([`serve`]). And here is what the answers are made from: the
//! table of running game clients ([`world`]), what is kept on disk ([`store`]), and the
//! operations themselves ([`ops`]).
//!
//! What a client's memory means is in `ccomem-core`. Here is when it is looked at
//! ([`client`]), how its messages are taken from it ([`ring_life`]), what comes of both
//! ([`follow`]), and the way from there to a running process ([`source`]). What is known of
//! the characters is kept in one book for each Windows account ([`books`]).
//!
//! The program reads its command line ([`args`]) and then runs for real ([`service`]), as a
//! Windows service or with administrator rights, or for tests ([`console`]). All ways run the
//! same loop ([`run`]).

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

pub mod args;
pub mod books;
pub mod client;
pub mod console;
mod files;
pub mod follow;
pub mod json;
pub mod ops;
pub mod request;
pub mod ring_life;
pub mod run;
mod serve;
pub mod service;
pub mod source;
pub mod store;
pub mod world;

pub use serve::{serve, serve_with, Answer, Handler, Limits};

/// What can be noted in the reader's log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    /// A game client was opened. Its process id follows.
    ClientOpened = 1,
    /// A game client could not be opened. Its process id follows.
    ClientRefused = 2,
    /// A game client was closed, or it ended. Its process id follows.
    ClientClosed = 3,
    /// A game client came to another state. Its process id and the number of the state follow.
    ClientState = 4,
    /// A book's file was no book, or could not be read.
    BookRefused = 5,
    /// A book could not be written.
    BookNotSaved = 6,
    /// Windows had no thread for a game client. Its process id follows.
    NoThread = 7,
}

/// Writes one line of the log to the standard error output: the number of the event, its word,
/// and whole numbers. No text can be given to it, so nothing that a game client or a caller
/// says can get into the log.
///
/// Nobody may be there to read it, and that is no reason to stop.
pub fn note(word: Word, numbers: &[u64]) {
    use std::io::Write;
    let mut line = format!("{} {word:?}", word as u32);
    for number in numbers {
        line.push_str(&format!(" {number}"));
    }
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Prints a line for whoever started the program. Give it words of the program's own and
/// numbers: never text that came from a pipe or from a process's memory.
///
/// A service has no output, and an output may be closed. Then nobody reads it, and that is
/// no reason to stop.
pub fn say(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{line}");
}
