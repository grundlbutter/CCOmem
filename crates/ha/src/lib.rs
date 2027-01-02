//! A summary of a person's characters for their own Home Assistant: the message itself, where
//! it may be sent, how the answer is read, when it is sent, and how a person sets it up.
//! `docs/DESIGN.md` section 7 says what is in it.
//!
//! The message is in format 1 of the "Classic Conquer" integration for Home Assistant, which
//! that integration describes for everybody who writes an app that sends. It is posted to
//! `<address>/api/webhook/<key>`. The key is the only thing that lets a sender in, so it is a
//! secret.
//!
//! - [`build`] makes the message from the book that the reader answers with. [`test_message`]
//!   is the message that changes nothing there. [`content_key`] tells whether two messages
//!   say the same.
//! - [`HaAddress`] and [`HaKey`] check what a person typed. [`pasted`] takes a whole webhook
//!   address apart. [`webhook`] puts the two together to the [`Target`] of a message.
//! - [`verdict`] reads the answer. Only one answer is a success, see [`Verdict::Taken`].
//! - [`Sender`] sends at the right moments while the program runs.
//! - [`ha_setup`], [`ha_test`] and [`ha_off`] are the three commands of a person, and
//!   [`load`] reads what was set up.
//! - [`connect`] sets it up from a window, and [`state`] says how it stands. Neither is there
//!   yet.
//!
//! The network, the settings, the file for the key and the console are reached through the
//! traits of `ccomem-ports` only. This crate makes no Windows calls.
//!
//! # The key is never shown
//!
//! A [`HaKey`] and a [`Target`] print `<key>` where the key would stand, with `{}` and with
//! `{:?}`. The key itself comes out of [`HaKey::expose`] and [`Target::expose`] only. No error
//! of this crate holds the text that was refused, and the text of a server's refusal is kept
//! without any word that is long enough to be a key.
//!
//! # Plain http stays at home
//!
//! An address with `http://` is taken only when its host is local by its form, so that the
//! key never crosses the internet unencrypted. Every other host needs `https://`.
//!
//! # How the parts go together
//!
//! ```
//! use ccomem_ha::{pasted, test_message, verdict, Verdict};
//!
//! // A made-up key. A real one is shown by the integration in Home Assistant.
//! let key = "made-up-".repeat(4);
//! let typed = format!("http://homeassistant.local:8123/api/webhook/{key}");
//!
//! let (address, key) = pasted(&typed).expect("a whole webhook address");
//! let target = ccomem_ha::webhook(&address, &key);
//! assert_eq!(
//!     target.to_string(),
//!     "http://homeassistant.local:8123/api/webhook/<key>"
//! );
//!
//! // Whatever sends the request gives it `target.expose()` and a message.
//! let message = test_message();
//! assert_eq!(message, br#"{"format":1,"test":true}"#);
//!
//! // And the answer is read like this.
//! let answer = br#"{"ok": true, "integration": "cco", "format": 1}"#;
//! assert_eq!(verdict(200, answer), Verdict::Taken);
//! assert_eq!(verdict(200, b""), Verdict::SomethingElseAnswered);
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::string_slice,
        clippy::arithmetic_side_effects
    )
)]

mod answer;
mod commands;
mod connect;
mod message;
mod sender;
mod target;

#[cfg(test)]
mod arbitrary;

pub use answer::{verdict, Verdict};
pub use commands::{ha_off, ha_setup, ha_test, load, OffOutcome, SetupOutcome, TestOutcome};
pub use connect::{connect, state, HaState};
pub use message::{build, content_key, test_message, ContentKey};
pub use sender::{Sender, State};
pub use target::{pasted, webhook, BadAddress, BadKey, HaAddress, HaKey, Target};
