//! The setup program of CCOmem, as a library.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

pub mod answer;
pub mod carried;
pub mod elevated;
pub mod flows;
pub mod machine;
pub mod names;
pub mod plan;
pub mod sentences;
pub mod sha256;
pub mod shortcut;
pub mod status;
pub mod wiring;
pub mod words;
