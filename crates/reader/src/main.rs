//! ccomem-reader: reads a person's own game characters from the running game client and
//! answers other programs on the same PC. It only reads, and it has no network code.

#![forbid(unsafe_code)]

use ccomem_reader::args::{parse, Way, USAGE};
use ccomem_reader::{console, say, service};
use ccomem_win_read::{keep_memory_out_of_reports, limit_library_search};
use std::process::ExitCode;

fn main() -> ExitCode {
    if let Err(error) = limit_library_search().and_then(|()| keep_memory_out_of_reports()) {
        say(&error.to_string());
        return ExitCode::FAILURE;
    }
    let status = match parse(std::env::args_os().skip(1)) {
        Some(Way::Service { on_demand }) => service::start(on_demand),
        Some(Way::Prompt) => service::prompt(),
        Some(Way::Console(console)) => console::start(console),
        Some(Way::Version) => {
            say(&format!("ccomem-reader {}", env!("CARGO_PKG_VERSION")));
            0
        }
        None => {
            say(USAGE);
            1
        }
    };
    ExitCode::from(u8::try_from(status).unwrap_or(1))
}
