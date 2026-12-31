//! `ccomem`, the program a person runs in a console.

#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    ccomem_app::program::console()
}
