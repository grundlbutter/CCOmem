//! The notice a person meets before this PC sends anything: what CCOmem reads, what it sends
//! and where, that their data stays theirs to delete, and one optional choice.
//!
//! This crate holds the words of the notice, the notice as a form for a console, and the
//! person's decision and how it is kept. It opens no window and makes no Windows calls: a
//! window is one more [`NoticeUi`], made elsewhere.
//!
//! Nothing here chooses for the person. The first time, the optional box is empty. In the
//! console only the typed word "agree" agrees: not Enter, and not the end of the input.

#![forbid(unsafe_code)]

mod console;
mod decision;
mod run;
mod words;

#[cfg(test)]
mod arbitrary;

pub use console::ConsoleForm;
pub use decision::{needs_notice, stored_decision, Answer, Decision, CONSENT_KEY};
pub use run::{run_notice, NoticeError, NoticeUi, Outcome};
pub use words::{
    agreed_before, notice, whole_text, BadSite, Notice, NOTICE_VERSION, TICKED_BEFORE,
};
