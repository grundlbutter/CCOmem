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
//! Without words it installs. What a person goes through then is in the library's `flows`.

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
use ccomem_setup::elevated::Step;
use ccomem_setup::flows::Flow;
use ccomem_setup::machine::facts_of_this_pc;
use ccomem_setup::plan::Facts;
use ccomem_setup::status::{Ended, Status};
use ccomem_setup::wiring;
use ccomem_setup::words::parse_os;
use ccomem_win_setup::{attach_parent_console, keep_memory_out_of_reports, limit_library_search};

fn main() -> ExitCode {
    // First of all, before any other call: Windows loads libraries for this program from
    // its own system folder only. If that cannot be had, the program does nothing at all.
    if limit_library_search().is_err() {
        return ExitCode::from(Status::Cancelled.code());
    }
    // Before the program holds anything of a person. If Windows refuses, the program goes on.
    let _ = keep_memory_out_of_reports();

    let words = parse_os(std::env::args_os().skip(1));
    let answer = answer(words, carried(), &ThisPc);

    print(&answer);
    let code = answer.ended.code();
    match u8::try_from(code) {
        Ok(code) => ExitCode::from(code),
        // With a number of Windows in it, it is too long for that. Nothing is left to do that
        // this would leave out.
        Err(_) => std::process::exit(code as i32),
    }
}

/// The PC that this program runs on.
struct ThisPc;

impl Pc for ThisPc {
    fn has_rights(&self) -> bool {
        wiring::has_rights()
    }

    fn facts(&self) -> Facts {
        facts_of_this_pc()
    }

    fn take(&self, step: Step, carried: &[Carried]) -> Ended {
        wiring::take(step, carried)
    }

    fn go(&self, flow: Flow) -> Status {
        wiring::go(flow)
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
