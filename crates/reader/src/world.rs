//! The table of game clients that run now, and where their characters' data comes from.
//!
//! The program calls [`World::tick`] every 2 seconds. It looks at Windows' list of
//! processes, opens the game clients that are new and drops the ones that have ended. The
//! callers of both pipes are answered from this table: each sees the clients of their own
//! Windows user in their own Windows session, and learns nothing of any other.

use ccomem_win_read::{clients, Caller, Found, GameProcess, OpenError, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a client that could not be opened is left alone before it is tried again.
pub const TRY_AGAIN: Duration = Duration::from_secs(30);

/// What is known of the characters of each Windows user.
pub trait BookSource: Send + Sync {
    /// The user's characters as a JSON array, each in the shape that `docs/PROTOCOL.md`
    /// gives in its section 5. The characters whose ids are in `skip` are left out.
    fn book_json(&self, user_sid: &str, skip: &BTreeSet<u64>) -> String;

    /// The ids of the user's characters whose game client runs now, skipped ones too.
    fn online(&self, user_sid: &str) -> Vec<u64>;

    /// The number of the build data in use: which game builds the program can read.
    fn serial(&self) -> u64;
}

/// A source that knows nothing: no characters, and build data number 0.
#[derive(Debug, Clone, Copy)]
pub struct NoBooks;

impl BookSource for NoBooks {
    fn book_json(&self, _user_sid: &str, _skip: &BTreeSet<u64>) -> String {
        "[]".to_string()
    }

    fn online(&self, _user_sid: &str) -> Vec<u64> {
        Vec::new()
    }

    fn serial(&self) -> u64 {
        0
    }
}

/// A game client that runs, opened for reading.
#[derive(Debug)]
pub struct Client {
    process: GameProcess,
    session: u32,
    user: String,
    build: Option<String>,
    known: bool,
    character: Option<u64>,
}

impl Client {
    /// Notes whose the opened client is. Its build and its character are not known.
    fn new(process: GameProcess) -> Result<Client> {
        Ok(Client {
            session: process.session()?,
            user: process.user()?,
            process,
            build: None,
            known: false,
            character: None,
        })
    }

    /// Its process id.
    pub fn pid(&self) -> u32 {
        self.process.pid()
    }

    /// The process, to read from.
    pub fn process(&self) -> &GameProcess {
        &self.process
    }

    /// The name of the game build it is, if that is known.
    pub fn build(&self) -> Option<&str> {
        self.build.as_deref()
    }

    /// Whether the program has the numbers for this build.
    pub fn known(&self) -> bool {
        self.known
    }

    /// The id of the character that is played in it, if that is known.
    pub fn character(&self) -> Option<u64> {
        self.character
    }

    /// Whether it is one of the caller's own: the same user in the same session.
    fn belongs_to(&self, caller: &Caller) -> bool {
        self.session == caller.session && self.user == caller.user_sid
    }
}

/// A client that could not be opened: when that was tried last, and why it failed.
type Refused = BTreeMap<u32, (Instant, OpenError)>;

/// Where the list of running game clients comes from.
type List = Box<dyn Fn() -> Result<Vec<Found>> + Send + Sync>;

/// What the callers are answered from.
#[derive(Default)]
struct Table {
    /// By process id.
    clients: BTreeMap<u32, Arc<Client>>,
    /// For each user, how often their clients or their book have changed.
    revs: BTreeMap<String, u64>,
}

impl Table {
    fn changed(&mut self, user: &str) {
        let rev = self.revs.entry(user.to_string()).or_default();
        *rev = rev.saturating_add(1);
    }
}

/// The table of game clients.
pub struct World {
    /// `None` when only one process is ever read. Then no list is asked for.
    list: Option<List>,
    table: Mutex<Table>,
    /// Held for the whole of a tick, so that there is one at a time. The table itself is
    /// held only for moments: no caller waits while a client is being opened.
    refused: Mutex<Refused>,
}

/// Locks, also when a thread that held the lock has failed. Each change under these locks
/// is whole at every moment, so what is behind the lock is sound.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl World {
    /// An empty table that finds every game client on the PC.
    #[allow(clippy::new_without_default)]
    pub fn new() -> World {
        World::listing(clients)
    }

    /// An empty table that takes the running game clients from `list`.
    pub fn listing(list: impl Fn() -> Result<Vec<Found>> + Send + Sync + 'static) -> World {
        World {
            list: Some(Box::new(list)),
            table: Mutex::default(),
            refused: Mutex::default(),
        }
    }

    /// A table of this one client. No other process is ever looked for or opened.
    pub fn only(process: GameProcess) -> Result<World> {
        let world = World {
            list: None,
            table: Mutex::default(),
            refused: Mutex::default(),
        };
        world.add(Client::new(process)?);
        Ok(world)
    }

    /// Brings the table up to date. `now` decides whether a client that could not be
    /// opened is tried again.
    ///
    /// If Windows gives no list, that is an error value. Clients that have ended are
    /// dropped all the same, and the others stay.
    pub fn tick(&self, now: Instant) -> Result<()> {
        let mut refused = lock(&self.refused);
        let Some(list) = &self.list else {
            self.drop_ended(None);
            return Ok(());
        };
        let listed: BTreeSet<u32> = match list() {
            Ok(found) => found.into_iter().map(|client| client.pid).collect(),
            Err(error) => {
                self.drop_ended(None);
                return Err(error);
            }
        };
        self.drop_ended(Some(&listed));
        refused.retain(|pid, _| listed.contains(pid));
        for pid in listed {
            let wait = refused
                .get(&pid)
                .is_some_and(|(tried, _)| now.saturating_duration_since(*tried) < TRY_AGAIN);
            if wait || lock(&self.table).clients.contains_key(&pid) {
                continue;
            }
            let opened = GameProcess::open(pid)
                .and_then(|process| Client::new(process).map_err(OpenError::Other));
            match opened {
                Ok(client) => {
                    refused.remove(&pid);
                    self.add(client);
                }
                // It ended after the list was made.
                Err(OpenError::Gone) => {
                    refused.remove(&pid);
                }
                Err(error) => {
                    refused.insert(pid, (now, error));
                }
            }
        }
        Ok(())
    }

    fn add(&self, client: Client) {
        let mut table = lock(&self.table);
        table.changed(&client.user);
        table.clients.insert(client.pid(), Arc::new(client));
    }

    /// Drops every client that has ended, and with a list also those that are not in it.
    ///
    /// Windows gives a process id to no other process while a handle to the first one is
    /// open, and each client in the table holds one. So a client that still runs is the one
    /// that was opened, and never another that got its number.
    fn drop_ended(&self, listed: Option<&BTreeSet<u32>>) {
        let mut table = lock(&self.table);
        let runs = |client: &Client| {
            client.process.alive() && listed.is_none_or(|pids| pids.contains(&client.pid()))
        };
        let ended: Vec<u32> = table
            .clients
            .iter()
            .filter(|(_, client)| !runs(client))
            .map(|(pid, _)| *pid)
            .collect();
        for pid in ended {
            if let Some(client) = table.clients.remove(&pid) {
                table.changed(&client.user);
            }
        }
    }

    /// The caller's own clients, in the order of their process ids.
    pub fn clients_of(&self, caller: &Caller) -> Vec<Arc<Client>> {
        let table = lock(&self.table);
        let own = |client: &&Arc<Client>| client.belongs_to(caller);
        table.clients.values().filter(own).cloned().collect()
    }

    /// The caller's own client with this process id. `None` for every other number,
    /// whatever process has it.
    pub fn client(&self, caller: &Caller, pid: u32) -> Option<Arc<Client>> {
        let client = lock(&self.table).clients.get(&pid).cloned()?;
        client.belongs_to(caller).then_some(client)
    }

    /// A number that rises whenever this user's list of clients or their book has changed.
    /// It says nothing of what other users do.
    pub fn rev(&self, user_sid: &str) -> u64 {
        lock(&self.table).revs.get(user_sid).copied().unwrap_or(0)
    }

    /// Notes that the book of this user has changed.
    pub fn book_changed(&self, user_sid: &str) {
        lock(&self.table).changed(user_sid);
    }

    /// The clients that could not be opened: their process ids, when each was tried last,
    /// and why it failed.
    pub fn not_readable(&self) -> Vec<(u32, Instant, OpenError)> {
        let refused = lock(&self.refused);
        let row = |(pid, (tried, error)): (&u32, &(Instant, OpenError))| (*pid, *tried, *error);
        refused.iter().map(row).collect()
    }
}
