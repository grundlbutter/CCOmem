//! The table of game clients. Most tests give it a list of processes of their own, so that
//! nothing else that runs on the PC changes what they see.

#[path = "common/game.rs"]
mod game;

use ccomem_core::builds::Way;
use ccomem_reader::world::{World, KEPT, MAX_CLIENTS, TRY_AGAIN};
use ccomem_win_read::{clients, Caller, Found, GameProcess, OpenError, WinError};
use game::{game, open, owner, SOMEBODY_ELSE};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A list of processes that a test changes, and the ids of those that were opened, or were
/// tried to be.
#[derive(Clone, Default)]
struct List(Arc<Mutex<Vec<Found>>>, Arc<Mutex<Vec<u32>>>);

fn row(pid: u32, owner: &Caller) -> Found {
    Found {
        pid,
        session: owner.session,
        user: Some(owner.user_sid.clone()),
    }
}

impl List {
    /// All of them belong to this user.
    fn set(&self, pids: &[u32], owner: &Caller) {
        self.set_rows(pids.iter().map(|pid| row(*pid, owner)).collect());
    }

    fn set_rows(&self, rows: Vec<Found>) {
        *self.0.lock().unwrap() = rows;
    }

    fn opened(&self) -> Vec<u32> {
        self.1.lock().unwrap().clone()
    }

    fn world(&self) -> World {
        let (list, opened) = (self.0.clone(), self.1.clone());
        World::with(
            Way::StandIn,
            move || Ok(list.lock().unwrap().clone()),
            move |pid| {
                opened.lock().unwrap().push(pid);
                GameProcess::open(pid)
            },
        )
    }
}

/// Somebody else on the same PC.
fn other_user(me: &Caller) -> Caller {
    Caller {
        user_sid: SOMEBODY_ELSE.to_string(),
        ..me.clone()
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
    world.came(&me);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me), [0; 0]);
    assert_eq!(world.rev(&me.user_sid), 0);

    list.set(&[first.pid()], &me);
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

    list.set(&[first.pid(), second.pid()], &me);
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
    list.set(&[], &me);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me), [0; 0]);
    assert!(world.rev(&me.user_sid) > after_end);
}

#[test]
fn the_real_list_finds_a_client() {
    let game = game();
    let me = owner(&game);
    // Others may run on this PC. A test opens none but its own.
    let pid = game.pid();
    let list = move || {
        let mut found = clients()?;
        found.retain(|client| client.pid == pid);
        Ok(found)
    };
    let world = World::with(Way::Ordinary, list, GameProcess::open);
    world.came(&me);
    world.tick(Instant::now()).unwrap();
    assert_eq!(pids(&world, &me), [pid]);
}

#[test]
fn others_see_nothing_of_a_client() {
    let game = game();
    let me = owner(&game);
    let world = World::only(open(&game)).unwrap();
    assert_eq!(pids(&world, &me), [game.pid()]);
    let other_user = other_user(&me);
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
    let me = owner(&game());
    world.came(&me);
    list.set(&[own], &me);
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
    list.set(&[], &me);
    world.tick(now + TRY_AGAIN).unwrap();
    assert_eq!(world.not_readable(), []);
}

#[test]
fn a_gone_process_is_not_remembered() {
    let list = List::default();
    let world = list.world();
    let mut ended = game();
    let me = owner(&ended);
    world.came(&me);
    ended.kill();
    list.set(&[ended.pid()], &me);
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
    let answers = Mutex::new(vec![Err(failure), Err(failure), Ok(vec![row(pid, &me)])]);
    let list = move || answers.lock().unwrap().pop().unwrap();
    let world = World::with(Way::StandIn, list, GameProcess::open);
    world.came(&me);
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

#[test]
fn nothing_is_opened_until_somebody_asks() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let game = game();
    let me = owner(&game);
    list.set(&[game.pid()], &me);
    for _ in 0..3 {
        world.tick(now).unwrap();
    }
    assert_eq!(list.opened(), [0; 0]);
    let counts = world.counts_of(&me);
    assert_eq!((counts.seen, counts.read), (1, 0));
    // The next tick after a program connected opens it, and it is opened once.
    world.came(&me);
    world.tick(now).unwrap();
    world.tick(now).unwrap();
    assert_eq!(list.opened(), [game.pid()]);
    assert_eq!(pids(&world, &me), [game.pid()]);
}

#[test]
fn closed_a_minute_after_the_last_one_left() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let game = game();
    let me = owner(&game);
    list.set(&[game.pid()], &me);
    world.came(&me);
    world.came(&me);
    world.tick(now).unwrap();
    let client = world.client(&me, game.pid()).unwrap();
    // One of two programs leaves, and much later the other one.
    world.left(&me, now);
    let later = now + Duration::from_secs(500);
    world.tick(later).unwrap();
    assert!(world.is_asked_for(&client, later));
    world.left(&me, later);
    assert_eq!(KEPT, Duration::from_secs(60));
    let last = later + KEPT - Duration::from_millis(1);
    world.tick(last).unwrap();
    assert!(world.is_asked_for(&client, last) && !client.closed());
    world.tick(later + KEPT).unwrap();
    assert!(!world.is_asked_for(&client, later + KEPT) && client.closed());
    assert_eq!(pids(&world, &me), [0; 0]);
    // The table has let go of it, so this was the last hold on the process.
    assert_eq!(Arc::strong_count(&client), 1);
    assert_eq!(list.opened(), [game.pid()]);
}

#[test]
fn a_program_that_comes_back_finds_it_open() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let (game, newer) = (game(), game());
    let me = owner(&game);
    list.set(&[game.pid()], &me);
    world.came(&me);
    world.tick(now).unwrap();
    world.left(&me, now);
    // While nobody is connected, no new one is opened.
    list.set(&[game.pid(), newer.pid()], &me);
    world.tick(now + Duration::from_secs(30)).unwrap();
    assert_eq!(list.opened(), [game.pid()]);
    world.came(&me);
    world.tick(now + Duration::from_secs(90)).unwrap();
    assert_eq!(list.opened(), [game.pid(), newer.pid()]);
}

#[test]
fn clients_of_others_are_never_opened() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let (mine, theirs) = (game(), game());
    let me = owner(&mine);
    let other = other_user(&me);
    let elsewhere = Caller {
        session: me.session + 1,
        ..me.clone()
    };
    let nobodys = Found {
        user: None,
        ..row(theirs.pid(), &me)
    };
    world.came(&me);
    for theirs in [
        row(theirs.pid(), &other),
        row(theirs.pid(), &elsewhere),
        nobodys,
    ] {
        list.set_rows(vec![row(mine.pid(), &me), theirs]);
        world.tick(now).unwrap();
        assert_eq!(world.counts_of(&me).seen, 1);
    }
    assert_eq!(list.opened(), [mine.pid()]);
    // The list was wrong about whose it is: then it is not kept.
    list.set(&[theirs.pid()], &other);
    world.came(&other);
    world.tick(now).unwrap();
    assert_eq!(list.opened(), [mine.pid(), theirs.pid()]);
    assert_eq!(pids(&world, &other), [0; 0]);
    assert_eq!(world.rev(SOMEBODY_ELSE), 0);
}

#[test]
fn a_refused_one_is_counted_for_its_user() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let me = owner(&game());
    let other = other_user(&me);
    list.set(&[std::process::id()], &me);
    world.came(&me);
    world.came(&other);
    world.tick(now).unwrap();
    let counts = world.counts_of(&me);
    assert_eq!((counts.seen, counts.refused, counts.read), (1, 1, 0));
    assert_eq!(world.counts_of(&other), Default::default());
}

#[test]
fn at_most_sixteen_of_one_user_are_open() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let games: Vec<_> = (0..=MAX_CLIENTS).map(|_| game()).collect();
    let me = owner(&games[0]);
    let all: Vec<u32> = games.iter().map(|game| game.pid()).collect();
    list.set(&all, &me);
    world.came(&me);
    world.tick(now).unwrap();
    world.tick(now).unwrap();
    assert_eq!(list.opened().len(), MAX_CLIENTS);
    assert_eq!(pids(&world, &me).len(), 16);
    assert_eq!(world.counts_of(&me).seen, 17);
}

#[test]
fn one_that_has_ended_counts_while_it_is_followed() {
    let (list, now) = (List::default(), Instant::now());
    let world = list.world();
    let mut games: Vec<_> = (0..MAX_CLIENTS).map(|_| game()).collect();
    let me = owner(&games[0]);
    let first: Vec<u32> = games.iter().map(|game| game.pid()).collect();
    list.set(&first, &me);
    world.came(&me);
    world.tick(now).unwrap();
    let mut followed = world.to_follow();
    assert_eq!(followed.len(), MAX_CLIENTS);

    // They all end, and new ones come. The threads that follow the first ones go on.
    games.clear();
    let games: Vec<_> = (0..MAX_CLIENTS).map(|_| game()).collect();
    let more: Vec<u32> = games.iter().map(|game| game.pid()).collect();
    list.set(&more, &me);
    world.tick(now).unwrap();
    assert!(followed.iter().all(|client| client.closed()));
    assert_eq!(pids(&world, &me), [0; 0]);
    // For each thread that ends there is room for one more.
    followed.truncate(MAX_CLIENTS - 3);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me).len(), 3);
    drop(followed);
    world.tick(now).unwrap();
    assert_eq!(pids(&world, &me).len(), MAX_CLIENTS);
}

#[test]
fn a_stand_in_is_closed_and_opened_too() {
    let game = game();
    let me = owner(&game);
    let world = World::only_for(open(&game), Duration::from_secs(2)).unwrap();
    let start = Instant::now();
    let client = world.client(&me, game.pid()).unwrap();
    // It is open from the start, and nothing is read of it before somebody asks.
    world.tick(start).unwrap();
    assert!(!client.closed() && !world.is_asked_for(&client, start));
    assert!(!world.is_awaited());
    world.tick(start + Duration::from_secs(3)).unwrap();
    assert!(client.closed());
    assert_eq!(pids(&world, &me), [0; 0]);

    // Somebody who comes does not wait for the next regular tick.
    world.came(&me);
    assert!(world.is_awaited());
    world.tick(start + Duration::from_secs(4)).unwrap();
    assert!(!world.is_awaited());
    assert_eq!(pids(&world, &me), [game.pid()]);
    let client = world.client(&me, game.pid()).unwrap();
    let left = start + Duration::from_secs(5);
    world.left(&me, left);
    assert_eq!((world.visits().open, world.visits().left), (0, Some(left)));
    world.tick(left + Duration::from_secs(1)).unwrap();
    assert!(!client.closed());
    world.tick(left + Duration::from_secs(2)).unwrap();
    assert!(client.closed());
}
