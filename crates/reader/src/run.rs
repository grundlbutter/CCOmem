//! The loop that both ways of running share.

use crate::books::Books;
use crate::follow::Follower;
use crate::ops::{DataPipe, RawPipe, Reader};
use crate::ring_life::{Search, Searcher};
use crate::source::{ProcessMemory, ProcessSource};
use crate::store::{Sid, Store};
use crate::world::{Client, Visits, World};
use crate::{note, serve, Word};
use ccomem_win_read::{Access, Owner, PipeError, PipeServer, StopFlag, WinError};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{Builder, Scope, ScopedJoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the table of game clients is brought up to date.
const EVERY: Duration = Duration::from_secs(2);

/// How often each game client's receive buffer is read.
const LISTEN_EVERY: Duration = Duration::from_millis(100);

/// What a reader is started with.
pub struct Setup {
    /// The table of game clients: all of them, or one.
    pub world: World,
    /// The folder for the reader's files. It must be there.
    pub folder: PathBuf,
    /// The name of the data pipe.
    pub data_pipe: String,
    /// The name of the raw pipe, if that is served.
    pub raw_pipe: Option<String>,
    /// Whom the pipes and the files belong to.
    pub owner: Owner,
    /// When it ends by itself. `None`: only when it is told to.
    pub ends: Option<Ends>,
}

/// When a reader that nobody asks ends by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ends {
    /// So long after its start, when no program has come.
    pub unasked: Duration,
    /// So long after the last connection has ended.
    pub alone: Duration,
}

impl Ends {
    /// The rule of the reader that a person starts when they need it.
    pub const ON_DEMAND: Ends = Ends {
        unasked: Duration::from_secs(60),
        alone: Duration::from_secs(30),
    };

    /// Whether it is time to end, for a reader that started at `started`.
    pub fn now_due(&self, started: Instant, visits: Visits, now: Instant) -> bool {
        let (since, most) = match visits.left {
            Some(left) => (left, self.alone),
            None => (started, self.unasked),
        };
        visits.open == 0 && now.saturating_duration_since(since) >= most
    }
}

/// Why a reader could not run, or could not go on.
#[derive(Debug)]
pub enum RunError {
    /// The files in its folder could not be read.
    Folder(io::Error),
    /// A pipe could not be made or served.
    Pipe(PipeError),
    /// Windows had no thread to give.
    Thread(io::Error),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Folder(error) => {
                write!(f, "the reader's data folder could not be read: {error}")
            }
            RunError::Pipe(PipeError::NameTaken) => {
                f.write_str("the reader's pipe is taken: another reader runs already")
            }
            RunError::Pipe(error) => write!(f, "the reader's pipe failed: {error}"),
            RunError::Thread(error) => write!(f, "no thread could be started: {error}"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<PipeError> for RunError {
    fn from(error: PipeError) -> RunError {
        RunError::Pipe(error)
    }
}

impl From<WinError> for RunError {
    fn from(error: WinError) -> RunError {
        RunError::Pipe(PipeError::Windows(error))
    }
}

/// Serves the pipes and keeps the table up to date, until the stop flag is set or the reader
/// ends by itself. Then it sets the flag. `ready` is called once, when both pipes can be opened.
///
/// When this comes back, every connection has ended, the pipes and the game clients are
/// closed, and the books are saved. They are saved before it waits for that as well. If a pipe
/// fails, the other one is stopped too.
pub fn run(setup: Setup, stop: &StopFlag, ready: impl FnOnce()) -> Result<(), RunError> {
    // The pipes come first: a second reader has to end here, before it touches the files.
    let pipe = |name: &str| PipeServer::create(name, Access::InteractiveUsers, setup.owner);
    let data_server = pipe(&setup.data_pipe)?;
    let raw_server = setup.raw_pipe.as_deref().map(pipe).transpose()?;
    let store = Store::open(&setup.folder, setup.owner).map_err(RunError::Folder)?;
    let books = Arc::new(Books::new(&setup.folder, store.clone()));
    let reader = Reader {
        store,
        world: setup.world,
        books: Box::new(Arc::clone(&books)),
        raw: setup.raw_pipe.is_some(),
        stop: stop.clone(),
    };
    let (data, raw) = (DataPipe(&reader), RawPipe(&reader));
    ready();

    let ended = std::thread::scope(|scope| {
        let started = Builder::new()
            .spawn_scoped(scope, || serve(data_server, &data, stop))
            .and_then(|first| {
                let Some(server) = raw_server else {
                    return Ok(vec![first]);
                };
                let second = Builder::new().spawn_scoped(scope, || serve(server, &raw, stop))?;
                Ok(vec![first, second])
            });
        let kept = match &started {
            Ok(_) => keep_up(scope, &reader.world, &books, setup.ends, stop),
            Err(_) => Ok(()),
        };
        // The flag may be set already. If the loop ended for another reason, the servers have
        // to be told.
        let told = stop.set();
        // First of all: whatever has to be waited for now, no book is lost for it.
        books.save_all();
        for server in started.map_err(RunError::Thread)? {
            // A thread that failed ends the whole program in a release build.
            if let Ok(served) = server.join() {
                served?;
            }
        }
        kept?;
        told?;
        Ok(())
    });
    // Nobody puts anything into a book any more. This writes what came since.
    books.save_all();
    ended
}

/// Brings the table up to date every 2 seconds, and at once when somebody new comes. Gives
/// each new game client a thread of its own, and saves the books that are due. Comes back when
/// the flag is set, or when it is time to end.
fn keep_up<'scope>(
    scope: &'scope Scope<'scope, '_>,
    world: &'scope World,
    books: &'scope Books,
    ends: Option<Ends>,
    stop: &'scope StopFlag,
) -> Result<(), WinError> {
    let started = Instant::now();
    loop {
        // Without a list the table stays as it is, and the next round asks again.
        let _ = world.tick(Instant::now());
        for client in world.to_follow() {
            let followed = Arc::clone(&client);
            let thread =
                Builder::new().spawn_scoped(scope, move || follow(&followed, world, books, stop));
            if thread.is_err() {
                note(Word::NoThread, &[client.pid().into()]);
                world.not_followed(&client);
            }
        }
        books.save_due(millis(started));
        let ticked = Instant::now();
        while ticked.elapsed() < EVERY && !world.is_awaited() {
            let due = |ends: Ends| ends.now_due(started, world.visits(), Instant::now());
            if stop.wait(LISTEN_EVERY)? || ends.is_some_and(due) {
                return Ok(());
            }
        }
    }
}

fn millis(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Makes the searches for one client's receive buffer, each on a thread of its own, so that the
/// looks at the client go on.
struct Apart<'scope, 'env> {
    scope: &'scope Scope<'scope, 'env>,
    client: &'scope Client,
    stop: &'scope StopFlag,
    running: Option<ScopedJoinHandle<'scope, Option<u64>>>,
}

impl Searcher for Apart<'_, '_> {
    fn begin(&mut self, search: Search) {
        let (client, stop) = (self.client, self.stop);
        let run = move || {
            let ends = || ended(client, stop);
            search.run(&ProcessMemory::new(client.process(), &ends))
        };
        self.running = Builder::new().spawn_scoped(self.scope, run).ok();
        if self.running.is_none() {
            note(Word::NoThread, &[client.pid().into()]);
        }
    }

    fn outcome(&mut self) -> Option<Option<u64>> {
        if self.running.as_ref().is_some_and(|one| !one.is_finished()) {
            return None;
        }
        // Without a thread nothing was found, and the next search is a while off.
        let found = self.running.take().and_then(|one| one.join().ok());
        Some(found.flatten())
    }
}

/// Whether nothing more may be read of a client. A flag that cannot be asked counts as set.
fn ended(client: &Client, stop: &StopFlag) -> bool {
    client.closed() || stop.is_set() != Ok(false)
}

/// Follows one game client until it is closed or the flag is set. Each client has a thread of
/// its own, so whatever one of them does, the others are read as before.
fn follow(client: &Client, world: &World, books: &Books, stop: &StopFlag) {
    std::thread::scope(|scope| {
        let mut searcher = Apart {
            scope,
            client,
            stop,
            running: None,
        };
        follow_with(client, world, books, stop, &mut searcher);
    });
}

fn follow_with(
    client: &Client,
    world: &World,
    books: &Books,
    stop: &StopFlag,
    searcher: &mut dyn Searcher,
) {
    let Some(user) = Sid::parse(client.user()) else {
        return;
    };
    let ends = || ended(client, stop);
    let memory = ProcessMemory::new(client.process(), &ends);
    let mut follower = Follower::new(world.way(), client.number(), user);
    let started = Instant::now();
    let mut source = None;
    while !ends() {
        let changed = if world.is_asked_for(client, Instant::now()) {
            // A client that is only just starting has no program image yet.
            source = source.or_else(|| ProcessSource::new(client.process()).ok());
            source.as_ref().is_some_and(|source| {
                let time = SystemTime::now().duration_since(UNIX_EPOCH);
                let time = time.map_or(0, |time| time.as_secs());
                follower.step_with(millis(started), time, source, &memory, searcher, books)
            })
        } else {
            follower.end(books)
        };
        if source.is_some() {
            world.show(client, follower.shown());
        }
        if changed {
            world.book_changed(client.user());
        }
        if stop.wait(LISTEN_EVERY) != Ok(false) {
            break;
        }
    }
    if follower.end(books) {
        world.book_changed(client.user());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_that_nobody_asks_ends() {
        let started = Instant::now();
        let at = |seconds: u64| started + Duration::from_secs(seconds);
        let due = |open: usize, left: Option<u64>, now: u64| {
            let left = left.map(at);
            Ends::ON_DEMAND.now_due(started, Visits { open, left }, at(now))
        };
        // Nobody has come: 60 seconds after the start.
        assert!(!due(0, None, 0) && !due(0, None, 59));
        assert!(due(0, None, 60) && due(0, None, 600));
        // Somebody is connected: never, whoever has left before.
        assert!(!due(1, None, 60) && !due(1, None, 100_000));
        assert!(!due(1, Some(10), 100_000) && !due(32, Some(10), 100_000));
        // The last one has left: 30 seconds after that, also soon after the start.
        assert!(!due(0, Some(5), 5) && !due(0, Some(5), 34) && due(0, Some(5), 35));
        assert!(!due(0, Some(500), 529) && due(0, Some(500), 530));
        // A clock that seems to go back ends nothing.
        assert!(!due(0, Some(500), 499));
    }
}
