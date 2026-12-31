//! The loop that both ways of running share.

use crate::books::Books;
use crate::follow::Follower;
use crate::ops::{DataPipe, RawPipe, Reader};
use crate::source::{ProcessMemory, ProcessSource};
use crate::store::{Sid, Store};
use crate::world::{Client, World};
use crate::{note, serve, Word};
use ccomem_win_read::{Access, Owner, PipeError, PipeServer, StopFlag, WinError};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{Builder, Scope};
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
    /// Whom the pipes belong to.
    pub owner: Owner,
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

/// Serves the pipes and keeps the table up to date, until the stop flag is set. `ready` is
/// called once, when both pipes can be opened.
///
/// When this comes back, every connection has ended, the pipes and the game clients are
/// closed, and the books are saved. If a pipe fails, the other one is stopped too.
pub fn run(setup: Setup, stop: &StopFlag, ready: impl FnOnce()) -> Result<(), RunError> {
    let store = Store::open(&setup.folder).map_err(RunError::Folder)?;
    let books = Arc::new(Books::new(&setup.folder, store.clone()));
    let reader = Reader {
        store,
        world: setup.world,
        books: Box::new(Arc::clone(&books)),
        raw: setup.raw_pipe.is_some(),
        stop: stop.clone(),
    };
    let pipe = |name: &str| PipeServer::create(name, Access::InteractiveUsers, setup.owner);
    let data_server = pipe(&setup.data_pipe)?;
    let raw_server = setup.raw_pipe.as_deref().map(pipe).transpose()?;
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
            Ok(_) => keep_up(scope, &reader.world, &books, stop),
            Err(_) => Ok(()),
        };
        // The flag is set already when the loop ended well. In every other case the servers
        // have to be told.
        let told = stop.set();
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
    // Nobody puts anything into a book any more.
    books.save_all();
    ended
}

/// Brings the table up to date every 2 seconds until the flag is set, gives each new game
/// client a thread of its own, and saves the books that are due.
fn keep_up<'scope>(
    scope: &'scope Scope<'scope, '_>,
    world: &'scope World,
    books: &'scope Books,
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
        if stop.wait(EVERY)? {
            return Ok(());
        }
    }
}

fn millis(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Follows one game client until it is closed or the flag is set. Each client has a thread of
/// its own, so whatever one of them does, the others are read as before.
fn follow(client: &Client, world: &World, books: &Books, stop: &StopFlag) {
    let Some(user) = Sid::parse(client.user()) else {
        return;
    };
    // A flag that cannot be asked counts as set.
    let ends = || client.closed() || stop.is_set() != Ok(false);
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
                follower.step(millis(started), time, source, &memory, books)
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
