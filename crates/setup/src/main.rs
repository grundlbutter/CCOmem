//! The setup program of CCOmem: `ccomem-setup.exe`, the one file a person downloads.
//!
//! This file only wires things together. What the words mean, what is printed and every
//! sentence are in the library beside it, and every call of Windows is in
//! `ccomem-win-setup`.
//!
//! It is a program for Windows' own subsystem, so no console window appears when a person
//! double-clicks it. The words that print still do so: into a pipe or a file when that is
//! where the output goes, and into the console window that the program was started from.
//!
//! So far the program answers the words that only print, and takes the steps that need
//! administrator rights when it has them. The words that open windows end with status 2.

#![windows_subsystem = "windows"]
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

use std::io::Write;
use std::process::ExitCode;

use ccomem_setup::answer::{answer, Answer, Pc};
use ccomem_setup::carried::{carried, Carried};
use ccomem_setup::elevated::{self, Step};
use ccomem_setup::machine::{facts_of_this_pc, Places, WindowsMachine};
use ccomem_setup::plan::Facts;
use ccomem_setup::status::Status;
use ccomem_setup::words::parse_os;
use ccomem_win_setup::{attach_parent_console, is_elevated, limit_library_search};

fn main() -> ExitCode {
    // First of all, before any other call: Windows loads libraries for this program from
    // its own system folder only. If that cannot be had, the program does nothing at all.
    if limit_library_search().is_err() {
        return ExitCode::from(Status::Cancelled.code());
    }

    let words = parse_os(std::env::args_os().skip(1));
    let answer = answer(words, carried(), &ThisPc);

    print(&answer);
    ExitCode::from(answer.status.code())
}

/// The PC that this program runs on.
struct ThisPc;

impl Pc for ThisPc {
    /// If Windows does not say whether this process has administrator rights, it counts as
    /// having none: the steps that need them are then refused.
    fn has_rights(&self) -> bool {
        is_elevated().unwrap_or(false)
    }

    fn facts(&self) -> Facts {
        facts_of_this_pc()
    }

    fn take(&self, step: Step, carried: &[Carried]) -> Status {
        match Places::of_this_pc() {
            Some(places) => elevated::take(&mut WindowsMachine::new(places), carried, step),
            None => step.without_places(),
        }
    }
}

/// Prints the answer: the lines that were asked for on the standard output, or the one
/// sentence of the status on the error output.
fn print(answer: &Answer) {
    // A program of Windows' own subsystem has no console by itself. If it cannot get the one
    // it was started from, what goes to a pipe or a file is still printed, so the result of
    // this call changes nothing here.
    let _ = attach_parent_console();

    // There may be nowhere to print to at all, and then there is nobody to tell: the status
    // that the program ends with still says what happened.
    let _ = std::io::stdout().write_all(answer.output().as_bytes());
    let _ = std::io::stderr().write_all(answer.error_output().as_bytes());
}
