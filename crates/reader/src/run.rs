//! The loop that both ways of running share.

use crate::ops::{DataPipe, RawPipe, Reader};
use crate::serve;
use crate::store::Store;
use crate::world::{NoBooks, World};
use ccomem_win_read::{Access, Owner, PipeError, PipeServer, StopFlag, WinError};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::thread::Builder;
use std::time::{Duration, Instant};

/// How often the table of game clients is brought up to date.
const EVERY: Duration = Duration::from_secs(2);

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
/// When this comes back, every connection has ended, and the pipes and the game clients are
/// closed. If a pipe fails, the other one is stopped too.
pub fn run(setup: Setup, stop: &StopFlag, ready: impl FnOnce()) -> Result<(), RunError> {
    let reader = Reader {
        store: Store::open(&setup.folder).map_err(RunError::Folder)?,
        world: setup.world,
        books: Box::new(NoBooks),
        raw: setup.raw_pipe.is_some(),
        stop: stop.clone(),
    };
    // The first callers find the table filled. If Windows gives no list now, it may give one
    // the next time.
    let _ = reader.world.tick(Instant::now());
    let pipe = |name: &str| PipeServer::create(name, Access::InteractiveUsers, setup.owner);
    let data_server = pipe(&setup.data_pipe)?;
    let raw_server = setup.raw_pipe.as_deref().map(pipe).transpose()?;
    let (data, raw) = (DataPipe(&reader), RawPipe(&reader));
    ready();

    std::thread::scope(|scope| {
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
            Ok(_) => keep_up(&reader.world, stop),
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
    })
}

/// Brings the table up to date every 2 seconds until the flag is set.
fn keep_up(world: &World, stop: &StopFlag) -> Result<(), WinError> {
    while !stop.wait(EVERY)? {
        // Without a list the table stays as it is, and the next round asks again.
        let _ = world.tick(Instant::now());
    }
    Ok(())
}
