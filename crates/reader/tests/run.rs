//! The loop that both ways of running share. This file has one test, because the test counts
//! the handles of its own process.

#[path = "../../../tools/pipeclient/client.rs"]
mod client;
#[path = "common/game.rs"]
mod game;

use ccomem_reader::run::{run, RunError, Setup};
use ccomem_reader::world::World;
use ccomem_win_read::{Owner, PipeError, StopFlag};
use client::{unique_name, Client, IDENTIFICATION, RIGHTS};
use game::{game, open, Folder};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

fn open_handles() -> u32 {
    let mut count = 0;
    // SAFETY: the first call only gives the fixed value that means "this process"; the
    // second is given that and a place for one number.
    let counted = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
    assert_ne!(counted, 0, "count the handles");
    count
}

#[test]
fn a_stop_ends_everything() {
    let game = game();
    let folder = Folder::new();
    let setup = |data_pipe: &str, raw_pipe: Option<&str>| Setup {
        world: World::only(open(&game)).unwrap(),
        folder: folder.0.clone(),
        data_pipe: data_pipe.to_string(),
        raw_pipe: raw_pipe.map(str::to_string),
        owner: Owner::ThisAccount,
        ends: None,
    };
    let round = || {
        let (data, raw) = (unique_name(), unique_name());
        let stop = StopFlag::new().unwrap();
        let (tell, ready) = channel();
        thread::scope(|scope| {
            let running = scope.spawn(|| {
                run(setup(&data, Some(&raw)), &stop, move || {
                    tell.send(()).unwrap();
                })
            });
            ready.recv().unwrap();
            let mut on_data = Client::open(&data);
            let mut on_raw = Client::open(&raw);
            assert!(on_data.ask_json("info").contains("\"raw\": true"));
            assert!(on_raw.ask_json("procs").contains("\"pid\": "));

            // A second reader cannot take the name, and says so.
            let second = run(setup(&data, None), &stop, || panic!("it must not start"));
            let error = second.unwrap_err();
            assert!(matches!(error, RunError::Pipe(PipeError::NameTaken)));

            // Both callers stay connected and say nothing.
            let started = Instant::now();
            stop.set().unwrap();
            running.join().unwrap().unwrap();
            assert!(started.elapsed() < Duration::from_secs(3));
            assert!(on_data.is_closed() && on_raw.is_closed());
        });
        for name in [&data, &raw] {
            let opened = Client::open_once(name, RIGHTS, Some(IDENTIFICATION));
            assert_eq!(opened.unwrap_err().raw_os_error(), Some(2));
        }
    };
    // The first rounds make what Windows keeps for the whole life of a program.
    (0..3).for_each(|_| round());
    let before = open_handles();
    (0..10).for_each(|_| round());
    // Windows ends helper threads of its own at times, so there may be fewer.
    assert!(open_handles() <= before, "{before} handles before");
}
