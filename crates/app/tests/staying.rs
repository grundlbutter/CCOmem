//! The built program `ccomemw`, which stays until somebody ends it: that it ends soon in every
//! state, and that nothing is reached while there is nothing to do. It lives without its window
//! here. What is around it is in `common/real.rs`.

#![cfg(feature = "stand-in")]

mod common;

use ccomem_app::address::{site_address, upload_address};
use ccomem_app::state::{App, Link};
use common::real::{unix_now, until, Pc, CCOMEM, CCOMEMW};
use common::{agreed_to, set};
use serde_json::json;
use std::io::{ErrorKind, Read};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a command that wants the end waits for it.
const PROMISED: Duration = Duration::from_secs(10);

/// Long enough for a program that looks every 2 seconds to have looked more than once.
const A_WHILE: Duration = Duration::from_secs(5);

/// Starts the program as the entry for the sign-in does, and waits until it is there.
fn stays(pc: &mut Pc) {
    let started = |pc: &Pc| pc.log().matches(" run started 0\n").count();
    let before = started(pc);
    pc.start(CCOMEMW);
    until("the program", || started(pc) > before);
    assert_eq!(pc.home().running_app(), Some(App::Background));
}

/// Ends the program with `ccomem stop`, which has to see that in the promised time.
fn ends(pc: &mut Pc) -> Duration {
    let started = Instant::now();
    let stopped = pc.ccomem(&["stop"]);
    assert_eq!(stopped, (0, String::from("CCOmem has stopped.\n")));
    assert_eq!(pc.ended(&["run"]), (0, String::new()));
    let took = started.elapsed();
    assert!(took < PROMISED, "it took {took:?}");
    assert!(!pc.folder.join("run.lock").exists());
    assert!(!pc.folder.join("run.stop").exists());
    took
}

/// A site that takes each connection and each request, and never answers.
struct Silent {
    port: u16,
    connections: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Silent {
    fn start() -> Silent {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (connections, stop) = (Arc::new(AtomicUsize::new(0)), Arc::default());
        let theirs = (Arc::clone(&connections), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            let (connections, stop): (Arc<AtomicUsize>, Arc<AtomicBool>) = theirs;
            let mut open = Vec::new();
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let _some_of_the_request = stream.read(&mut [0; 64]);
                        open.push(stream);
                        connections.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept failed: {error}"),
                }
            }
        });
        Silent {
            port,
            connections,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _a_failed_server_fails_its_test_anyway = thread.join();
        }
    }
}

// ---- It ends in every state ----

#[test]
fn it_ends_while_a_site_gives_no_answer() {
    let mut pc = Pc::new();
    let silent = Silent::start();
    let mut link = pc.home().link().unwrap().unwrap();
    link.site = site_address(&format!("http://127.0.0.1:{}", silent.port)).unwrap();
    link.upload = upload_address(&link.site.to_string(), &link.site).unwrap();
    pc.home().save_link(&link).unwrap();
    stays(&mut pc);
    until("the request", || {
        silent.connections.load(Ordering::SeqCst) > 0
    });
    // The request is given up.
    assert!(ends(&mut pc) < Duration::from_secs(5));
    assert!(pc.log().ends_with(" run ended 0\n"));
    drop(silent);
    pc.finish();
}

/// Whoever in the program goes on waiting does not keep it: it ends itself.
#[test]
fn it_ends_while_something_in_it_still_waits() {
    let mut pc = Pc::new();
    pc.slow.store(true, Ordering::SeqCst);
    stays(&mut pc);
    until("the question", || !pc.asked.lock().unwrap().is_empty());
    let took = ends(&mut pc);
    assert!(took > Duration::from_secs(6), "it was not kept waiting");
    let log = pc.log();
    assert!(log.ends_with(" run cut-short 0\n"), "{log}");
    pc.finish();
}

#[test]
fn it_ends_soon_while_it_reads_and_sends() {
    let mut pc = Pc::new();
    stays(&mut pc);
    until("the first batch", || !pc.batches().is_empty());
    assert!(ends(&mut pc) < Duration::from_secs(5));
    assert!(pc.log().ends_with(" run ended 0\n"));
    pc.finish();
}

// ---- Nothing is reached while there is nothing to do ----

#[test]
fn before_the_yes_it_stays_and_reaches_nothing() {
    let mut pc = Pc::new();
    pc.set_up_ha();
    set(&pc.home(), "consent", json!(null));
    stays(&mut pc);
    until("the reason", || pc.log().contains(" loop not-agreed 0\n"));
    std::thread::sleep(A_WHILE);
    assert_eq!(pc.connections(), (0, 0, 0));
    assert!(ends(&mut pc) < Duration::from_secs(5));
    let log = pc.log();
    assert_eq!(log.matches(" loop ").count(), 1, "{log}");
    assert_eq!(pc.connections(), (0, 0, 0));
    pc.finish();
}

/// A yes that another program wrote is noticed without a new start.
#[test]
fn a_yes_in_a_console_begins_the_work() {
    let mut pc = Pc::new();
    set(&pc.home(), "consent", json!(null));
    stays(&mut pc);
    until("the reason", || pc.log().contains(" loop not-agreed 0\n"));
    set(&pc.home(), "consent", agreed_to("127.0.0.1"));
    until("the first batch", || !pc.batches().is_empty());
    // And so is a yes that is taken back.
    set(&pc.home(), "consent", json!({"agreed": false}));
    until("the silence", || {
        pc.log().matches(" loop not-agreed 0\n").count() == 2
    });
    ends(&mut pc);
    pc.finish();
}

#[test]
fn without_a_link_it_stays_and_asks_no_reader() {
    let mut pc = Pc::new();
    let link = pc.home().link().unwrap().unwrap();
    pc.home().remove_link().unwrap();
    stays(&mut pc);
    until("the reason", || {
        pc.log().contains(" loop nothing-to-do 0\n")
    });
    std::thread::sleep(A_WHILE);
    assert_eq!(pc.connections(), (0, 0, 0));
    // A link that was made elsewhere is noticed.
    pc.home().save_link(&link).unwrap();
    until("the first batch", || !pc.batches().is_empty());
    ends(&mut pc);
    pc.finish();
}

#[test]
fn home_assistant_that_was_set_up_is_noticed() {
    let mut pc = Pc::new();
    pc.home().remove_link().unwrap();
    stays(&mut pc);
    until("the reason", || {
        pc.log().contains(" loop nothing-to-do 0\n")
    });
    pc.set_up_ha();
    until("the first message", || !pc.ha.messages().is_empty());
    ends(&mut pc);
    // It hears that the program ended.
    assert_eq!(pc.ha.messages().last().unwrap().1["running"], false);
    pc.finish();
}

#[test]
fn after_the_site_ended_the_link_it_stays() {
    let mut pc = Pc::new();
    pc.server.door.lock().unwrap().standing["linked"] = json!(false);
    stays(&mut pc);
    until("the end of the link", || {
        pc.log().contains(" loop link-ended 0\n")
    });
    let reached = pc.connections();
    std::thread::sleep(A_WHILE);
    assert_eq!(pc.connections(), reached);
    ends(&mut pc);
    // The next start knows it, and asks nobody.
    stays(&mut pc);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(pc.connections(), reached);
    ends(&mut pc);
    pc.finish();
}

// ---- There is one of it ----

#[test]
fn a_second_one_leaves_the_first_alone() {
    let mut pc = Pc::new();
    stays(&mut pc);
    let started = Instant::now();
    pc.start(CCOMEMW);
    assert_eq!(pc.ended(&["run"]), (0, String::new()));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(pc.log().matches(" run started 0\n").count(), 1);
    ends(&mut pc);
    pc.finish();
}

/// The one in the console is not ended by it, and not waited for.
#[test]
fn one_in_a_console_keeps_it_out() {
    let mut pc = Pc::new();
    pc.start(CCOMEM);
    until("the first one", || {
        pc.home().running_app() == Some(App::Console)
    });
    for (words, status) in [(&["run"][..], 0), (&["show"], 1), (&[], 1)] {
        pc.program(CCOMEMW, words);
        assert_eq!(pc.ended(words), (status, String::new()), "{words:?}");
    }
    assert_eq!(pc.home().running_app(), Some(App::Console));
    pc.stop();
    pc.finish();
}

// ---- After an update ----

/// The files of version 0.1 have none of the newer fields. Nobody has to do anything, and what
/// was not sent before is not sent now.
#[test]
fn the_files_of_the_version_before_are_enough() {
    let mut pc = Pc::new();
    let file = pc.folder.join("link.json");
    let mut link: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for newer in ["linked_at", "send_new", "met"] {
        link.as_object_mut().unwrap().remove(newer);
    }
    std::fs::write(&file, link.to_string()).unwrap();
    let mut before: Link = pc.home().link().unwrap().unwrap();
    stays(&mut pc);
    until("the first batch", || !pc.batches().is_empty());
    until("the question", || pc.log().contains(" waiting  1\n"));
    ends(&mut pc);
    assert_eq!(common::real::names(&pc.batches()[0]), ["Alpha"]);
    let after = pc.home().link().unwrap().unwrap();
    assert!(!after.send_new);
    before.number = after.number;
    assert_eq!(
        (after.allowed, after.refused),
        (before.allowed, before.refused)
    );
    assert!(unix_now() > 0);
    pc.finish();
}
