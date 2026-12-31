//! The logic of the CCOmem reader: the program that reads a person's own game clients and
//! answers other programs on the same PC.
//!
//! This crate makes no Windows call. Those are in `ccomem-win-read`, each behind a safe
//! function. Here is what a caller on a pipe may ask and how it is answered: reading a
//! request ([`request`]), writing JSON ([`json`]), and serving the callers of a pipe, each
//! on a thread of their own ([`serve`]). And here is what the answers are made from: the
//! table of running game clients ([`world`]), what is kept on disk ([`store`]), and the
//! operations themselves ([`ops`]).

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

pub mod json;
pub mod ops;
pub mod request;
mod serve;
pub mod store;
pub mod world;

pub use serve::{serve, serve_with, Answer, Handler, Limits};
