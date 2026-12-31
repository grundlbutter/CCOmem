//! The way for tests and for people who write other tools: it reads one process, for as long
//! as its standard input is open.

use crate::args::Console;
use crate::run::{run, Setup};
use crate::say;
use crate::world::World;
use ccomem_win_read::{is_elevated, GameProcess, OpenError, Owner, StopFlag, GAME_CLIENT};
use std::io::{self, ErrorKind, Read, Write};
use std::thread::Builder;

/// Runs until the standard input closes, and gives back the program's exit status.
pub fn start(console: Console) -> u32 {
    match serve_one(console) {
        Ok(()) => 0,
        Err(line) => {
            say(&line);
            1
        }
    }
}

fn serve_one(console: Console) -> Result<(), String> {
    let plain = |error: ccomem_win_read::WinError| error.to_string();
    // What a program with administrator rights makes belongs to the group Administrators,
    // and that is what callers know the real reader's pipes by.
    if is_elevated().map_err(plain)? {
        return Err("this way of running does not take administrator rights".to_string());
    }
    let pid = console.stand_in;
    let process = GameProcess::open(pid).map_err(|error| match error {
        OpenError::NotAGameClient => format!("process {pid} is not named {GAME_CLIENT}"),
        OpenError::Gone => format!("there is no process {pid}"),
        error => format!("process {pid} cannot be read: {error}"),
    })?;
    let own = std::process::id();
    let setup = Setup {
        world: World::only_for(process, console.keep).map_err(plain)?,
        folder: console.data,
        data_pipe: format!("ccomem-data-test-{own}"),
        raw_pipe: console.raw.then(|| format!("ccomem-raw-test-{own}")),
        owner: Owner::ThisAccount,
        ends: None,
    };

    let mut names = format!("data pipe: {}\n", setup.data_pipe);
    if let Some(raw) = &setup.raw_pipe {
        names.push_str(&format!("raw pipe: {raw}\n"));
    }
    let print = move || {
        // Whoever closed the standard output does not want to know.
        let mut out = io::stdout();
        let _ = out.write_all(names.as_bytes()).and_then(|()| out.flush());
    };

    let stop = StopFlag::new().map_err(plain)?;
    let at_end = stop.clone();
    // Nobody waits for this thread: it may still wait for input when the program ends.
    Builder::new()
        .spawn(move || {
            until_closed(io::stdin());
            if at_end.set().is_err() {
                // Without the flag there is no other way to end.
                std::process::exit(1);
            }
        })
        .map_err(|error| format!("no thread could be started: {error}"))?;
    run(setup, &stop, print).map_err(|error| error.to_string())
}

/// Reads until there is nothing more. What is read is thrown away.
fn until_closed(mut input: impl Read) {
    let mut bytes = [0; 256];
    loop {
        match input.read(&mut bytes) {
            Ok(0) => return,
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}
