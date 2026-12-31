//! `ccomem`, the program a person runs. It only puts the real things of this
//! PC and the library together.

#![forbid(unsafe_code)]

use ccomem_app::commands::{parse, run, Command};
use ccomem_app::outside::{
    Console, CtrlC, CtrlCOrCommand, KeptAnswer, Outside, PcClock, Terminal, UsualBrowser,
    WindowsKeys, WindowsRandom,
};
use ccomem_app::reader::InstalledReader;
use ccomem_app::state::Home;
use ccomem_app::web::{WinHttp, WinHttpUntil};
use std::process::ExitCode;

fn main() -> ExitCode {
    let console = Terminal::default();
    let words: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = match parse(&words) {
        Ok(command) => command,
        Err(error) => {
            console.say(&error.to_string());
            return ExitCode::from(2);
        }
    };
    let home = match ccomem_win_user::local_app_data() {
        Ok(folder) => Home::new(folder.join("CCOmem")),
        Err(error) => {
            console.say(&format!("Your own folder could not be found: {error}."));
            return ExitCode::FAILURE;
        }
    };
    let mut outside = Outside {
        web: &WinHttp,
        clock: &PcClock::start(),
        console: &console,
        keys: &WindowsKeys,
        browser: &UsualBrowser,
        random: &WindowsRandom,
        readers: &InstalledReader,
        notice: &KeptAnswer,
        stop: &CtrlC,
    };
    // Any other command ends at once with Ctrl+C, as a person expects.
    let stop = CtrlCOrCommand(&home);
    let web = WinHttpUntil(&stop);
    if command == Command::Run {
        (outside.stop, outside.web) = (&stop, &web);
        if let Err(error) = ccomem_win_user::listen_for_stop() {
            console.say(&format!("Ctrl+C will end the program at once: {error}."));
        }
    }
    if run(command, &outside, &home) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
