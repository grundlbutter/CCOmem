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
//! ([`client`]), and the way from there to a running process ([`source`]).
//!
//! The program reads its command line ([`args`]) and then runs in one of two ways: as a
//! Windows service ([`service`]), or for tests ([`console`]). Both run the same loop
//! ([`run`]).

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
pub mod client;
pub mod console;
pub mod json;
pub mod ops;
pub mod request;
pub mod run;
mod serve;
pub mod service;
pub mod source;
pub mod store;
pub mod world;

pub use serve::{serve, serve_with, Answer, Handler, Limits};

/// Prints a line for whoever started the program. Give it words of the program's own and
/// numbers: never text that came from a pipe or from a process's memory.
///
/// A service has no output, and an output may be closed. Then nobody reads it, and that is
/// no reason to stop.
pub fn say(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{line}");
}
