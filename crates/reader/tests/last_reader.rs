//! What the reader says, read by the app that is built to read it: both programs run here, with a
//! stand-in game between them. A test of one side alone cannot see that the two differ.

#[path = "common/alpha.rs"]
mod alpha;
#[path = "../../../tools/pipeclient/client.rs"]
mod client;
#[path = "common/game.rs"]
mod game;
#[path = "common/program.rs"]
mod program;
#[path = "common/ring.rs"]
mod ring;

use alpha::{alpha, Playing};
use client::Client;
// alpha.rs takes `lay` from here.
#[allow(unused_imports)]
use game::{driver, game, lay, Folder};
use program::{refused_as_administrator, Running};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The app as a development build, which takes a stand-in for the reader.
fn app() -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("app-of-the-stand-in");
    let built = Command::new(std::env::var_os("CARGO").expect("Cargo runs the tests"))
        .args(["build", "--locked", "--offline", "--jobs", "4"])
        .args(["--package", "ccomem-app", "--bin", "ccomem"])
        .args(["--features", "stand-in", "--target-dir"])
        .arg(&target)
        .env_remove("CARGO_BUILD_TARGET")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{said}");
    target.join("debug").join("ccomem.exe")
}

/// `ccomem status` asks the reader and says how many game clients the server confirmed.
#[test]
fn status_counts_the_confirmed_clients() {
    if refused_as_administrator() {
        return;
    }
    let app = app();
    let mut game = game();
    let mut playing = Playing::start(&mut game, alpha());
    let uid = playing.world.uid;
    let (data, home) = (Folder::new(), Folder::new());
    // The person agreed to the notice for the site that is built in.
    let settings = r#"{"consent": {"agreed": true, "share": false, "version": 1,
        "at": 1900000000, "site": "cco.ccoverwatch.com"}}"#;
    std::fs::write(home.0.join("settings.json"), settings).unwrap();
    let mut reader = Running::start(game.pid(), &data, &["--raw"]);
    let (pipe, raw) = (reader.name("data pipe: "), reader.name("raw pipe: "));
    let caller = &mut Client::open(&pipe);
    let on_raw = &mut Client::open(&raw);

    let started = Instant::now();
    let until = |what: &str, done: &mut dyn FnMut() -> bool| {
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(40), "{what}");
            sleep(Duration::from_millis(50));
        }
    };
    let place = format!("where {}", game.pid());
    until("the receive buffer", &mut || {
        !on_raw.ask_json(&place).contains("\"ring\": null")
    });
    playing.world.silver = 60_000;
    playing.show(&mut game);
    playing.hear(&mut game, ring::attribute(uid, 5, 60_000));
    let own = format!("\"own_message\": [{}]", game.pid());
    until("the message", &mut || {
        caller.ask_json("info").contains(&own)
    });

    let said = Command::new(app)
        .args(["--stand-in", &pipe, env!("CARGO_BIN_EXE_ccomem-reader")])
        .arg("--home")
        .arg(&home.0)
        .arg("status")
        .stdin(Stdio::null())
        .creation_flags(driver::CREATE_NO_WINDOW)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    assert!(said.contains("seen: 1, read: 1"), "{said}");
    assert!(
        said.contains("confirmed by the server as your own character: 1."),
        "{said}"
    );
    assert_eq!(reader.close().0, Some(0));
}
