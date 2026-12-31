//! The table of game clients that run now, and where their characters' data comes from.
//!
//! The program calls [`World::tick`] every 2 seconds. It looks at Windows' list of
//! processes, opens the game clients that are new and drops the ones that have ended. The
//! callers of both pipes are answered from this table: each sees the clients of their own
//! Windows user in their own Windows session, and learns nothing of any other.
//!
//! A game client is opened only while a program of its user, in its session, holds a
//! connection to one of the pipes open. When the last one has left, the client stays open for
//! [`KEPT`], so that a program that is started anew finds it as it was. Then it is closed. Of
//! clients that nobody asks for, only their number is known.

use crate::client::State;
use crate::follow::Shown;
use crate::{note, Word};
use ccomem_core::builds::Way;
use ccomem_win_read::{clients, Caller, Found, GameProcess, OpenError, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a client that could not be opened is left alone before it is tried again.
pub const TRY_AGAIN: Duration = Duration::from_secs(30);

/// How long the clients of a user stay open after their last program has left.
pub const KEPT: Duration = Duration::from_secs(60);

/// The most game clients of one user in one session that are open at once. The game itself
/// allows far fewer.
pub const MAX_CLIENTS: usize = 16;

/// What is known of the characters of each Windows user.
pub trait BookSource: Send + Sync {
    /// The user's characters as a JSON array, each in the shape that `docs/PROTOCOL.md`
    /// gives in its section 5. The characters whose ids are in `skip` are left out.
    fn book_json(&self, user_sid: &str, skip: &BTreeSet<u64>) -> String;

    /// The ids of the user's characters whose game client runs now, skipped ones too.
    fn online(&self, user_sid: &str) -> Vec<u64>;

    /// The number of the build data in use: which game builds the program can read.
    fn serial(&self) -> u64;

    /// The user said to skip a character, or no longer to skip it. `false` when what is kept
    /// of it could not be removed.
    fn set_skip(&self, _user_sid: &str, _uid: u64, _skip: bool) -> bool {
        true
    }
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

/// Whose a game client is: the session, and the user's security identifier.
type Owner = (u32, String);

fn owner_of(caller: &Caller) -> Owner {
    (caller.session, caller.user_sid.clone())
}

/// A game client that runs, opened for reading.
#[derive(Debug)]
pub struct Client {
    /// No other client gets the same number while the program runs.
    number: u32,
    process: GameProcess,
    owner: Owner,
    elevated: bool,
    /// Set when the table no longer has it. Whoever still reads it stops then.
    closed: AtomicBool,
    followed: AtomicBool,
    /// `None` until the first look.
    shown: Mutex<Option<Shown>>,
}

impl Client {
    /// Notes whose the opened client is. Its build and its character are not known.
    fn new(process: GameProcess, number: u32) -> Result<Client> {
        Ok(Client {
            number,
            owner: (process.session()?, process.user()?),
            // This is only counted. What Windows does not say counts as no.
            elevated: process.elevated().unwrap_or(false),
            process,
            closed: AtomicBool::new(false),
            followed: AtomicBool::new(false),
            shown: Mutex::default(),
        })
    }

    /// Its process id.
    pub fn pid(&self) -> u32 {
        self.process.pid()
    }

    /// A number that no other client has, also none that comes later.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// The process, to read from.
    pub fn process(&self) -> &GameProcess {
        &self.process
    }

    /// The security identifier of the user it runs as.
    pub fn user(&self) -> &str {
        &self.owner.1
    }

    /// What the last look showed. `None` before the first one.
    pub fn shown(&self) -> Option<Shown> {
        *lock(&self.shown)
    }

    /// The name of the game build it is, if that is known.
    pub fn build(&self) -> Option<&'static str> {
        self.shown()?.build
    }

    /// Whether the program has the numbers for this build.
    pub fn known(&self) -> bool {
        self.build().is_some()
    }

    /// The id of the character that is played in it, if that is known.
    pub fn character(&self) -> Option<u64> {
        self.shown()?.character
    }

    /// Whether the table no longer has it, so that nothing more may be read of it.
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// Whether it is one of the caller's own: the same user in the same session.
    fn belongs_to(&self, caller: &Caller) -> bool {
        self.owner.0 == caller.session && self.owner.1 == caller.user_sid
    }
}

/// How it stands with the game clients of one caller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    /// Those that run.
    pub seen: u32,
    /// Those whose character is read.
    pub read: u32,
    /// Those with no character in the game world.
    pub no_character: u32,
    /// Those of a build that the program has no numbers for.
    pub unknown_build: u32,
    /// Those whose memory made no sense at the last look.
    pub unreadable: u32,
    /// Those that got the messages of another character than they show.
    pub stopped: u32,
    /// Those that could not be opened.
    pub refused: u32,
    /// Those of the opened ones that run with administrator rights.
    pub elevated: u32,
    /// The process ids of those that are read and got a message that only the own character
    /// is told, about the character they show.
    pub own_message: Vec<u32>,
}

/// A client that could not be opened.
struct Refused {
    owner: Owner,
    /// When it was tried last.
    tried: Instant,
    error: OpenError,
}

/// The programs of one user in one session that ask for their game clients.
#[derive(Default)]
struct Asking {
    /// How many connections they have open.
    open: usize,
    /// When the last connection ended that was open.
    left: Option<Instant>,
}

impl Asking {
    /// Whether their clients may be read: somebody asks, or did until a moment ago.
    fn lasts(&self, now: Instant) -> bool {
        let kept = |left: Instant| now.saturating_duration_since(left) < KEPT;
        self.open > 0 || self.left.is_some_and(kept)
    }
}

/// Where the list of running game clients comes from.
type List = Box<dyn Fn() -> Result<Vec<Found>> + Send + Sync>;

/// How one of them is opened.
type Open = Box<dyn Fn(u32) -> std::result::Result<GameProcess, OpenError> + Send + Sync>;

/// What the callers are answered from.
#[derive(Default)]
struct Table {
    /// By process id.
    clients: BTreeMap<u32, Arc<Client>>,
    /// How many clients the last list had for each user in each session.
    seen: BTreeMap<Owner, u32>,
    /// How many of those could not be opened.
    refused: BTreeMap<Owner, u32>,
    /// For each user, how often their clients or their book have changed.
    revs: BTreeMap<String, u64>,
}

impl Table {
    fn changed(&mut self, user: &str) {
        let rev = self.revs.entry(user.to_string()).or_default();
        *rev = rev.saturating_add(1);
    }

    /// Drops every client for which `stays` says no.
    fn keep(&mut self, stays: impl Fn(&Client) -> bool) {
        let gone: Vec<Arc<Client>> = self
            .clients
            .values()
            .filter(|client| !stays(client))
            .cloned()
            .collect();
        for client in gone {
            client.closed.store(true, Ordering::Relaxed);
            self.clients.remove(&client.pid());
            self.changed(client.user());
            note(Word::ClientClosed, &[client.pid().into()]);
        }
    }
}

/// The table of game clients.
pub struct World {
    way: Way,
    /// `None` when only one process is ever read. Then no list is asked for.
    source: Option<(List, Open)>,
    table: Mutex<Table>,
    asking: Mutex<BTreeMap<Owner, Asking>>,
    /// By process id. Held for the whole of a tick, so that there is one at a time. The table
    /// itself is held only for moments: no caller waits while a client is being opened.
    refused: Mutex<BTreeMap<u32, Refused>>,
    /// The number of the client that was opened last.
    numbers: AtomicU32,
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
        World::with(Way::Ordinary, clients, GameProcess::open)
    }

    /// An empty table that takes the running game clients from `list` and opens them with
    /// `open`. `way` says how their build is recognised.
    pub fn with(
        way: Way,
        list: impl Fn() -> Result<Vec<Found>> + Send + Sync + 'static,
        open: impl Fn(u32) -> std::result::Result<GameProcess, OpenError> + Send + Sync + 'static,
    ) -> World {
        World::from_source(way, Some((Box::new(list), Box::new(open))))
    }

    /// A table of this one client, a stand-in for the game. It is open already, and stays
    /// open. No other process is ever looked for or opened. It is read under the same rule as
    /// all others: while somebody asks.
    pub fn only(process: GameProcess) -> Result<World> {
        let world = World::from_source(Way::StandIn, None);
        world.add(Client::new(process, world.next_number())?);
        Ok(world)
    }

    fn from_source(way: Way, source: Option<(List, Open)>) -> World {
        World {
            way,
            source,
            table: Mutex::default(),
            asking: Mutex::default(),
            refused: Mutex::default(),
            numbers: AtomicU32::new(0),
        }
    }

    fn next_number(&self) -> u32 {
        self.numbers.fetch_add(1, Ordering::Relaxed)
    }

    /// How the build of a client is recognised.
    pub fn way(&self) -> Way {
        self.way
    }

    /// A program of this user, in this session, has opened a connection.
    pub fn came(&self, caller: &Caller) {
        let mut asking = lock(&self.asking);
        asking.entry(owner_of(caller)).or_default().open += 1;
    }

    /// A connection of theirs has ended.
    pub fn left(&self, caller: &Caller, now: Instant) {
        if let Some(asking) = lock(&self.asking).get_mut(&owner_of(caller)) {
            asking.open = asking.open.saturating_sub(1);
            asking.left = Some(now);
        }
    }

    /// Whether this client may be read now: somebody asks for it, or did until a moment ago.
    pub fn is_asked_for(&self, client: &Client, now: Instant) -> bool {
        let asking = lock(&self.asking);
        asking.get(&client.owner).is_some_and(|one| one.lasts(now))
    }

    /// Whose clients stay open now, and for each whether new ones are opened as well.
    fn asked(&self, now: Instant) -> BTreeMap<Owner, bool> {
        let mut asking = lock(&self.asking);
        asking.retain(|_, one| one.lasts(now));
        let row = |(owner, one): (&Owner, &Asking)| (owner.clone(), one.open > 0);
        asking.iter().map(row).collect()
    }

    /// Brings the table up to date. `now` decides whether a client that could not be
    /// opened is tried again, and whose clients are closed.
    ///
    /// If Windows gives no list, that is an error value. Clients that have ended are
    /// dropped all the same, and the others stay.
    pub fn tick(&self, now: Instant) -> Result<()> {
        let mut refused = lock(&self.refused);
        let asked = self.asked(now);
        let Some((list, open)) = &self.source else {
            lock(&self.table).keep(|client| client.process.alive());
            return Ok(());
        };
        // Windows gives a process id to no other process while a handle to the first one is
        // open, and each client in the table holds one. So a client that still runs is the
        // one that was opened, and never another that got its number.
        let stays = |client: &Client| client.process.alive() && asked.contains_key(&client.owner);
        let found = match list() {
            Ok(found) => found,
            Err(error) => {
                lock(&self.table).keep(stays);
                return Err(error);
            }
        };
        let listed: BTreeSet<u32> = found.iter().map(|client| client.pid).collect();
        refused.retain(|pid, one| listed.contains(pid) && asked.contains_key(&one.owner));
        {
            let mut table = lock(&self.table);
            table.keep(|client| stays(client) && listed.contains(&client.pid()));
            table.seen.clear();
            for one in &found {
                if let Some(user) = &one.user {
                    let owner = (one.session, user.clone());
                    *table.seen.entry(owner).or_default() += 1;
                }
            }
        }
        for Found { pid, session, user } in found {
            // Whose this one is, Windows does not say. So nobody asks for it.
            let Some(user) = user else {
                continue;
            };
            let owner = (session, user);
            let (is_open, opened) = {
                let table = lock(&self.table);
                let theirs = table.clients.values().filter(|one| one.owner == owner);
                (table.clients.contains_key(&pid), theirs.count())
            };
            let wait = refused
                .get(&pid)
                .is_some_and(|one| now.saturating_duration_since(one.tried) < TRY_AGAIN);
            if asked.get(&owner) != Some(&true) || is_open || opened >= MAX_CLIENTS || wait {
                continue;
            }
            let client = open(pid).and_then(|process| {
                Client::new(process, self.next_number()).map_err(OpenError::Other)
            });
            match client {
                Ok(client) => {
                    refused.remove(&pid);
                    // The one in the list may have ended, and another may have its number.
                    if client.owner == owner {
                        note(Word::ClientOpened, &[pid.into()]);
                        self.add(client);
                    }
                }
                // It ended after the list was made.
                Err(OpenError::Gone) => {
                    refused.remove(&pid);
                }
                Err(error) => {
                    note(Word::ClientRefused, &[pid.into()]);
                    let one = Refused {
                        owner,
                        tried: now,
                        error,
                    };
                    refused.insert(pid, one);
                }
            }
        }
        let mut counted = BTreeMap::new();
        for one in refused.values() {
            *counted.entry(one.owner.clone()).or_default() += 1;
        }
        lock(&self.table).refused = counted;
        Ok(())
    }

    fn add(&self, client: Client) {
        let mut table = lock(&self.table);
        table.changed(client.user());
        table.clients.insert(client.pid(), Arc::new(client));
    }

    /// The clients that nobody follows yet. Whoever calls this follows them from now on.
    pub fn to_follow(&self) -> Vec<Arc<Client>> {
        let table = lock(&self.table);
        let new = |client: &&Arc<Client>| !client.followed.swap(true, Ordering::Relaxed);
        table.clients.values().filter(new).cloned().collect()
    }

    /// Nobody follows this client after all. It is offered again.
    pub fn not_followed(&self, client: &Client) {
        client.followed.store(false, Ordering::Relaxed);
    }

    /// Notes what a look at a client showed, for the answers.
    pub fn show(&self, client: &Client, shown: Shown) {
        let before = lock(&client.shown).replace(shown);
        if before == Some(shown) {
            return;
        }
        if before.map(|one| one.state) != Some(shown.state) {
            note(
                Word::ClientState,
                &[client.pid().into(), shown.state as u64],
            );
        }
        let told = |one: Shown| (one.build, one.character);
        if before.map_or((None, None), told) != told(shown) {
            lock(&self.table).changed(client.user());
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

    /// How it stands with the caller's own clients.
    pub fn counts_of(&self, caller: &Caller) -> Counts {
        let owner = owner_of(caller);
        let clients = self.clients_of(caller);
        let (listed, refused) = {
            let table = lock(&self.table);
            let of = |counted: &BTreeMap<Owner, u32>| counted.get(&owner).copied().unwrap_or(0);
            (of(&table.seen), of(&table.refused))
        };
        let mut counts = Counts {
            // One that was opened may be newer than the list, or there is no list.
            seen: listed.max(u32::try_from(clients.len()).unwrap_or(u32::MAX)),
            refused,
            ..Counts::default()
        };
        for client in clients {
            counts.elevated += u32::from(client.elevated);
            let Some(shown) = client.shown() else {
                continue;
            };
            let count = match shown.state {
                State::Reading => &mut counts.read,
                State::NoCharacter => &mut counts.no_character,
                State::UnknownBuild => &mut counts.unknown_build,
                State::Unreadable => &mut counts.unreadable,
                State::Stopped => &mut counts.stopped,
            };
            *count += 1;
            if shown.own_message {
                counts.own_message.push(client.pid());
            }
        }
        counts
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
        let row = |(pid, one): (&u32, &Refused)| (*pid, one.tried, one.error);
        refused.iter().map(row).collect()
    }
}
