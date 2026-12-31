//! The table of game clients. Most tests give it a list of processes of their own, so that
//! nothing else that runs on the PC changes what they see.

#[path = "common/game.rs"]
mod game;

use ccomem_reader::world::{World, TRY_AGAIN};
use ccomem_win_read::{Caller, Found, OpenError, WinError};
use game::{game, open, owner, SOMEBODY_ELSE};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A list of processes that a test changes.
#[derive(Clone, Default)]
struct List(Arc<Mutex<Vec<u32>>>);

impl List {
    fn set(&self, pids: &[u32]) {
        *self.0.lock().unwrap() = pids.to_vec();
    }

    fn world(&self) -> World {
        let list = self.0.clone();
        World::listing(move || {
            let pids = list.lock().unwrap().clone();
            Ok(pids.into_iter().map(|pid| Found { pid }).collect())
        })
    }
}

fn pids(world: &World, caller: &Caller) -> Vec<u32> {
    let clients = world.clients_of(caller);
    clients.iter().map(|client| client.pid()).collect()
}

#[test]
fn clients_come_and_go() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let mut first = game();
    let second = game();
    let me = owner(&first);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me), [0; 0]);
    assert_eq!(world.rev(&me.user_sid), 0);

    list.set(&[first.pid()]);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me), [first.pid()]);
    let after_first = world.rev(&me.user_sid);
    assert!(after_first > 0);
    let client = world.client(&me, first.pid()).unwrap();
    assert_eq!(client.build(), None);
    assert!(!client.known());
    assert_eq!(client.character(), None);
    drop(client);

    // Nothing changed, so the number does not rise.
    world.tick(now + Duration::from_secs(2)).unwrap();
    assert_eq!(world.rev(&me.user_sid), after_first);

    list.set(&[first.pid(), second.pid()]);
    world.tick(now).unwrap();
    let mut both = [first.pid(), second.pid()];
    both.sort_unstable();
    assert_eq!(pids(&world, &me), both);
    let after_second = world.rev(&me.user_sid);
    assert!(after_second > after_first);

    // It ended, and the list still shows it.
    first.kill();
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me), [second.pid()]);
    let after_end = world.rev(&me.user_sid);
    assert!(after_end > after_second);
    world.tick(now).unwrap();
    assert_eq!(world.rev(&me.user_sid), after_end);

    // It is no longer in the list.
    list.set(&[]);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me), [0; 0]);
    assert!(world.rev(&me.user_sid) > after_end);
}

#[test]
fn the_real_list_finds_a_client() {
    let game = game();
    let me = owner(&game);
    let world = World::new();
    world.tick(Instant::now()).unwrap();
    // Others may run on this PC, so only this one is looked for.
    assert!(pids(&world, &me).contains(&game.pid()));
}

#[test]
fn others_see_nothing_of_a_client() {
    let game = game();
    let me = owner(&game);
    let world = World::only(open(&game)).unwrap();
    assert_eq!(pids(&world, &me), [game.pid()]);
    let other_user = Caller {
        user_sid: SOMEBODY_ELSE.to_string(),
        ..me.clone()
    };
    let other_session = Caller {
        session: me.session + 1,
        ..me.clone()
    };
    for other in [&other_user, &other_session] {
        assert_eq!(pids(&world, other), [0; 0]);
        assert!(world.client(other, game.pid()).is_none());
    }
    // Not even that something changed.
    assert_eq!(world.rev(SOMEBODY_ELSE), 0);
}

#[test]
fn a_refused_client_is_tried_again_later() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    // This test program is no game client, so it is never opened.
    let own = std::process::id();
    list.set(&[own]);
    world.tick(now).unwrap();
    let tried = |at: Instant| vec![(own, at, OpenError::NotAGameClient)];
    assert_eq!(world.not_readable(), tried(now));
    assert_eq!(TRY_AGAIN, Duration::from_secs(30));
    world
        .tick(now + TRY_AGAIN - Duration::from_millis(1))
        .unwrap();
    assert_eq!(world.not_readable(), tried(now));
    world.tick(now + TRY_AGAIN).unwrap();
    assert_eq!(world.not_readable(), tried(now + TRY_AGAIN));
    // It has ended, so it is forgotten.
    list.set(&[]);
    world.tick(now + TRY_AGAIN).unwrap();
    assert_eq!(world.not_readable(), []);
}

#[test]
fn a_gone_process_is_not_remembered() {
    let list = List::default();
    let world = list.world();
    let mut ended = game();
    ended.kill();
    list.set(&[ended.pid()]);
    world.tick(Instant::now()).unwrap();
    assert_eq!(world.not_readable(), []);
}

#[test]
fn one_process_only_when_asked_for_one() {
    let mut game = game();
    let other = self::game();
    let me = owner(&game);
    let world = World::only(open(&game)).unwrap();
    world.tick(Instant::now()).unwrap();
    assert_eq!(pids(&world, &me), [game.pid()]);
    assert!(world.client(&me, other.pid()).is_none());
    let rev = world.rev(&me.user_sid);
    game.kill();
    world.tick(Instant::now()).unwrap();
    assert_eq!(pids(&world, &me), [0; 0]);
    assert!(world.rev(&me.user_sid) > rev);
}

#[test]
fn a_failed_list_loses_no_running_client() {
    let mut game = game();
    let me = owner(&game);
    let pid = game.pid();
    let failure = WinError {
        call: "a call",
        code: 1,
    };
    let answers = Mutex::new(vec![Err(failure), Err(failure), Ok(vec![Found { pid }])]);
    let world = World::listing(move || answers.lock().unwrap().pop().unwrap());
    world.tick(Instant::now()).unwrap();
    assert_eq!(world.tick(Instant::now()), Err(failure));
    assert_eq!(pids(&world, &me), [pid]);
    // One that ended is dropped all the same.
    game.kill();
    assert_eq!(world.tick(Instant::now()), Err(failure));
    assert_eq!(pids(&world, &me), [0; 0]);
}

#[test]
fn a_changed_book_counts_for_its_user_only() {
    let world = List::default().world();
    world.book_changed(SOMEBODY_ELSE);
    assert_eq!(world.rev(SOMEBODY_ELSE), 1);
    assert_eq!(world.rev("S-1-5-21-1-2-3-1002"), 0);
}
