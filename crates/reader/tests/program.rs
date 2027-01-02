//! The built program, started as a person or another program would start it.

#[path = "../../../tools/pipeclient/client.rs"]
mod client;
#[path = "common/game.rs"]
mod game;
#[path = "common/program.rs"]
mod program;

use client::{Client, IDENTIFICATION, RIGHTS};
use game::{game, Folder};
use program::{refused_as_administrator, run, Running};
use std::io::Read;
use std::thread::sleep;
use std::time::{Duration, Instant};

fn is_not_there(pipe: &str) -> bool {
    match Client::open_once(pipe, RIGHTS, Some(IDENTIFICATION)) {
        Ok(_) => false,
        Err(error) => error.raw_os_error() == Some(2),
    }
}

#[test]
fn both_pipes_are_served() {
    if refused_as_administrator() {
        return;
    }
    let mut game = game();
    let folder = Folder::new();
    let (pid, at) = (game.pid(), game.alloc(4096));
    game.write(at, b"Alpha, Bravo, Charlie");
    let mut reader = Running::start(pid, &folder, &["--raw"]);
    let own = reader.child.id();
    let (data, raw) = (reader.name("data pipe: "), reader.name("raw pipe: "));
    assert_eq!(data, format!("ccomem-data-test-{own}"));
    assert_eq!(raw, format!("ccomem-raw-test-{own}"));

    let mut on_data = Client::open(&data);
    let info = on_data.ask_json("info");
    let version = env!("CARGO_PKG_VERSION");
    let expected = format!(
        "{{\"ok\": true, \"api\": 1, \"program\": \"{version}\", \"builds\": \
         {{\"serial\": 2}}, \"raw\": true, \"rev\": "
    );
    assert!(info.starts_with(&expected), "{info}");
    let clients = format!(
        "{{\"ok\": true, \"clients\": [{{\"pid\": {pid}, \"build\": null, \
         \"known\": false, \"image\": null, \"character\": null}}]}}"
    );
    assert_eq!(on_data.ask_json("clients"), clients);
    let book = on_data.ask_json("book");
    assert!(
        book.ends_with("\"online\": [], \"characters\": []}"),
        "{book}"
    );
    assert_eq!(on_data.ask_json("skip 1001"), "{\"ok\": true}");
    assert_eq!(folder.names().len(), 1);

    let mut on_raw = Client::open(&raw);
    let (kind, bytes) = on_raw.ask(&format!("read {pid} {at:x} 21"));
    assert_eq!((kind, &bytes[..]), (b'B', &b"Alpha, Bravo, Charlie"[..]));

    // The table is brought up to date every 2 seconds.
    game.kill();
    let give_up = Instant::now() + Duration::from_secs(10);
    while on_data.ask_json("clients") != "{\"ok\": true, \"clients\": []}" {
        assert!(Instant::now() < give_up, "the client is still in the list");
        sleep(Duration::from_millis(50));
    }

    // Both callers are still connected.
    let (status, time) = reader.close();
    assert_eq!(status, Some(0));
    assert!(time < Duration::from_secs(3), "it took {time:?}");
    assert!(is_not_there(&data) && is_not_there(&raw));
}

#[test]
fn no_raw_pipe_unless_asked_for() {
    if refused_as_administrator() {
        return;
    }
    let game = game();
    let folder = Folder::new();
    let mut reader = Running::start(game.pid(), &folder, &[]);
    let data = reader.name("data pipe: ");
    let info = Client::open(&data).ask_json("info");
    assert!(info.contains("\"raw\": false"), "{info}");
    assert!(is_not_there(&data.replace("data", "raw")));
    // It printed the one name and nothing more.
    assert_eq!(reader.close().0, Some(0));
    let mut rest = String::new();
    reader.out.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "");
}

#[test]
fn two_readers_do_not_meet() {
    if refused_as_administrator() {
        return;
    }
    let games = [game(), game()];
    let folders = [Folder::new(), Folder::new()];
    let mut readers = [0, 1].map(|at| Running::start(games[at].pid(), &folders[at], &[]));
    let names = [0, 1].map(|at| readers[at].name("data pipe: "));
    assert_ne!(names[0], names[1]);
    for at in [0, 1] {
        let clients = Client::open(&names[at]).ask_json("clients");
        let expected = format!("[{{\"pid\": {}, ", games[at].pid());
        assert!(clients.contains(&expected), "{clients}");
        assert_eq!(clients.matches("\"pid\"").count(), 1);
    }
}

#[test]
fn another_program_is_not_read() {
    if refused_as_administrator() {
        return;
    }
    let own = std::process::id().to_string();
    let (status, said) = run(&["console", "--stand-in", &own, "--data", "."]);
    assert_eq!(status, Some(1));
    let expected = format!("process {own} is not named ImConquer.exe\n");
    assert_eq!(said, expected);
}

#[test]
fn a_missing_process_or_folder_is_said() {
    if refused_as_administrator() {
        return;
    }
    let mut game = game();
    let folder = Folder::new();
    let none = folder.0.join("none");
    let pid = game.pid().to_string();
    let arguments = [
        "console",
        "--stand-in",
        &pid,
        "--data",
        none.to_str().unwrap(),
    ];
    let (status, said) = run(&arguments);
    assert_eq!(status, Some(1));
    assert!(said.starts_with("the reader's data folder"), "{said}");
    game.kill();
    let (status, said) = run(&arguments);
    assert_eq!(status, Some(1));
    assert_eq!(said, format!("there is no process {pid}\n"));
}

#[test]
fn a_service_is_started_by_windows() {
    let (status, said) = run(&["service"]);
    assert_eq!(status, Some(2));
    assert_eq!(said, "this is started by Windows as a service\n");
}

#[test]
fn a_reader_out_of_place_makes_no_pipe() {
    // Without administrator rights, and in any case not from Program Files.
    let (status, said) = run(&["prompt"]);
    assert_eq!(status, Some(3));
    assert!(said.starts_with("the reader runs only as the system or with administrator rights"));
    assert_eq!(said.lines().count(), 1);
    let (status, said) = run(&["service", "--on-demand"]);
    assert_eq!(status, Some(2));
    assert_eq!(said, "this is started by Windows as a service\n");
}

#[test]
fn started_with_nothing_it_names_its_ways() {
    for arguments in [&[][..], &["help"]] {
        let (status, said) = run(arguments);
        assert_eq!(status, Some(1));
        for way in ["service", "prompt", "console --stand-in", "version"] {
            let line = format!("\n  ccomem-reader {way}");
            assert!(said.contains(&line), "{said}");
        }
    }
    let (status, said) = run(&["version"]);
    assert_eq!(status, Some(0));
    assert_eq!(
        said,
        format!("ccomem-reader {}\n", env!("CARGO_PKG_VERSION"))
    );
}
