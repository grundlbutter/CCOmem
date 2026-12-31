//! `ccomemw`, which reads and sends without a console window.

#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

fn main() -> std::process::ExitCode {
    ccomem_app::program::windowless()
}
