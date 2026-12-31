//! `ccomem`, the program a person runs. For now it only says which version
//! it is.

#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    // `println!` would end the program with a panic when nobody reads the output.
    match writeln!(std::io::stdout(), "CCOmem {}", ccomem_app::version()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
