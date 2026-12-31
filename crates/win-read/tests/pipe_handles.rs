//! Nothing stays open after a connection. This test has a file, and so a process, of its
//! own: it counts the handles of the whole process, and other tests would open and close
//! theirs meanwhile.

mod common;

use ccomem_win_read::{Access, Kind, Owner, PipeError, PipeServer, StopFlag};
use common::client::{unique_name, Client, ANONYMOUS, RIGHTS};
use common::open_handles;
use std::time::Duration;

/// A time limit that no round reaches.
const SOON: Duration = Duration::from_secs(5);

/// One connection from its start to its end. There are six kinds of round, for the ways
/// in which a connection can end.
fn round(server: &mut PipeServer, name: &str, stop: &StopFlag, number: usize) {
    match number % 6 {
        // The caller leaves at once.
        0 => {
            drop(Client::open(name));
            let mut connection = server.accept(stop).unwrap().unwrap();
            connection.caller().unwrap();
            assert_eq!(connection.read_request(SOON).unwrap(), None);
        }
        // A request and its answer.
        1 => {
            let mut client = Client::open(name);
            let mut connection = server.accept(stop).unwrap().unwrap();
            client.send(b"info");
            assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
            connection.write_answer(Kind::Json, b"{}", SOON).unwrap();
            assert_eq!(client.receive().unwrap(), (b'J', b"{}".to_vec()));
            drop(client);
            connection.end(SOON);
        }
        // A request that is cut off.
        2 => {
            let mut client = Client::open(name);
            client.send_raw(&[9, 0, 0, 0, b'i']);
            drop(client);
            let mut connection = server.accept(stop).unwrap().unwrap();
            assert_eq!(
                connection.read_request(SOON).unwrap_err(),
                PipeError::Closed
            );
        }
        // A caller that Windows does not name.
        3 => {
            let _client = Client::open_with(name, RIGHTS, Some(ANONYMOUS)).unwrap();
            let connection = server.accept(stop).unwrap().unwrap();
            connection.caller().unwrap_err();
        }
        // A caller that sends nothing: the read is called off. A time limit of nothing
        // does that without a wait.
        4 => {
            let _client = Client::open(name);
            let mut connection = server.accept(stop).unwrap().unwrap();
            assert_eq!(
                connection.read_request(Duration::ZERO).unwrap_err(),
                PipeError::TimedOut
            );
        }
        // A caller that reads nothing: the write is called off. And a second server that
        // finds the name taken.
        _ => {
            let _client = Client::open(name);
            let mut connection = server.accept(stop).unwrap().unwrap();
            assert_eq!(
                connection
                    .write_answer(Kind::Bytes, &[7; 200_000], Duration::ZERO)
                    .unwrap_err(),
                PipeError::TimedOut
            );
            assert_eq!(
                PipeServer::create(name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err(),
                PipeError::NameTaken
            );
        }
    }
}

#[test]
fn no_handle_is_left_open() {
    let name = unique_name();
    let mut server =
        PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
    let stop = StopFlag::new().unwrap();
    // The first rounds make Windows and this program open what they open only once.
    for number in 0..12 {
        round(&mut server, &name, &stop, number);
    }
    let before = open_handles();
    for number in 0..2000 {
        round(&mut server, &name, &stop, number);
    }
    assert_eq!(open_handles(), before);
    // The server itself holds two: its pipe and the event it waits with.
    drop(server);
    assert_eq!(open_handles(), before - 2);
}
