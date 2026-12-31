//! The operations of both pipes. `docs/LOCAL-API.md` gives each in its sections 3 and 4.

use crate::json::{ErrorWord, Json};
use crate::request::{Range, Request};
use crate::store::{Sid, Store, StoreError};
use crate::world::{BookSource, Client, World};
use crate::{Answer, Handler};
use ccomem_win_read::{Caller, ReadError};
use std::sync::Arc;

/// The version of the local API.
const API: u32 = 1;

/// What stands in an answer of `read_many` in place of the length of a range that could not
/// be read.
const NOT_READ: u32 = u32::MAX;

/// What the answers are made from. Both pipes share it.
pub struct Reader {
    /// The game clients that run now.
    pub world: World,
    /// The characters that each user said to skip.
    pub store: Store,
    /// What is known of each user's characters.
    pub books: Box<dyn BookSource>,
    /// Whether the raw pipe is served as well.
    pub raw: bool,
}

/// Answers the requests of the data pipe.
pub struct DataPipe<'a>(pub &'a Reader);

/// Answers the requests of the raw pipe.
pub struct RawPipe<'a>(pub &'a Reader);

impl Handler for DataPipe<'_> {
    fn handle(&self, caller: &Caller, request: &Request) -> Answer {
        let Some(user) = Sid::parse(&caller.user_sid) else {
            return nobody();
        };
        match request {
            Request::Info => self.0.info(caller),
            Request::Clients => self.0.clients(caller),
            Request::Book => self.0.book(&user),
            Request::Skip { uid } => self.0.set_skip(&user, *uid, true),
            Request::Unskip { uid } => self.0.set_skip(&user, *uid, false),
            Request::Procs
            | Request::Regions { .. }
            | Request::Read { .. }
            | Request::ReadMany { .. } => unknown(),
        }
    }
}

impl Handler for RawPipe<'_> {
    fn handle(&self, caller: &Caller, request: &Request) -> Answer {
        if Sid::parse(&caller.user_sid).is_none() {
            return nobody();
        }
        // `None` stands for a process id that is not one of the caller's own clients.
        let with = |pid: &u32, answer: &dyn Fn(&Client) -> Answer| {
            let client = self.0.world.client(caller, *pid);
            client.map_or_else(not_yours, |client| answer(&client))
        };
        match request {
            Request::Procs => self.0.procs(caller),
            Request::Regions { pid } => with(pid, &regions),
            Request::Read { pid, addr, len } => with(pid, &|client| read(client, *addr, *len)),
            Request::ReadMany { pid, ranges } => with(pid, &|client| read_many(client, ranges)),
            Request::Info
            | Request::Clients
            | Request::Book
            | Request::Skip { .. }
            | Request::Unskip { .. } => unknown(),
        }
    }
}

impl Reader {
    fn info(&self, caller: &Caller) -> Answer {
        ok([
            ("api", Json::from(API)),
            ("program", Json::from(env!("CARGO_PKG_VERSION"))),
            ("builds", self.builds()),
            ("raw", Json::from(self.raw)),
            ("rev", Json::from(self.world.rev(&caller.user_sid))),
        ])
    }

    fn clients(&self, caller: &Caller) -> Answer {
        let one = |client: Arc<Client>| {
            Json::object([
                ("pid", Json::from(client.pid())),
                ("build", Json::from(client.build())),
                ("known", Json::from(client.known())),
                ("character", Json::from(client.character())),
            ])
        };
        let clients = self.world.clients_of(caller).into_iter().map(one).collect();
        ok([("clients", Json::Array(clients))])
    }

    fn book(&self, user: &Sid) -> Answer {
        // The number is taken first. If the book changes while the rest is put together,
        // the caller has a number that is too low, and asks again.
        let rev = self.world.rev(user.as_str());
        let skip = self.store.skipped(user);
        let mut online = self.books.online(user.as_str());
        online.retain(|uid| !skip.contains(uid));
        ok([
            ("rev", Json::from(rev)),
            ("builds", self.builds()),
            (
                "online",
                Json::Array(online.into_iter().map(Json::from).collect()),
            ),
            (
                "characters",
                Json::Written(self.books.book_json(user.as_str(), &skip)),
            ),
        ])
    }

    fn set_skip(&self, user: &Sid, uid: u32, skip: bool) -> Answer {
        let uid = u64::from(uid);
        let changed = if skip {
            self.store.skip(user, uid)
        } else {
            self.store.unskip(user, uid)
        };
        match changed {
            Ok(changed) => {
                if changed {
                    self.world.book_changed(user.as_str());
                }
                ok([])
            }
            Err(StoreError::Full) => Answer::error(
                ErrorWord::TooLarge,
                "the list of skipped characters is full",
            ),
            // The document has no word for a disk that takes nothing. This one says that
            // asking again later may help.
            Err(StoreError::File(_)) => Answer::error(
                ErrorWord::Busy,
                "the list of skipped characters could not be saved",
            ),
        }
    }

    fn procs(&self, caller: &Caller) -> Answer {
        let one = |client: Arc<Client>| {
            Json::object([
                ("pid", Json::from(client.pid())),
                ("build", Json::from(client.build())),
            ])
        };
        let procs = self.world.clients_of(caller).into_iter().map(one).collect();
        ok([("procs", Json::Array(procs))])
    }

    fn builds(&self) -> Json {
        Json::object([("serial", Json::from(self.books.serial()))])
    }
}

fn regions(client: &Client) -> Answer {
    let Ok(regions) = client.process().regions() else {
        return failed(if client.process().alive() {
            ReadError::Unreadable
        } else {
            ReadError::Gone
        });
    };
    // A process that has ended may still answer, with no regions at all.
    if regions.is_empty() && !client.process().alive() {
        return failed(ReadError::Gone);
    }
    let rows = regions
        .iter()
        .map(|region| {
            Json::Array(vec![
                Json::from(region.base),
                Json::from(region.size),
                Json::from(region.protect),
                Json::from(region.kind),
            ])
        })
        .collect();
    ok([("regions", Json::Array(rows))])
}

fn read(client: &Client, addr: u64, len: u32) -> Answer {
    match client.process().read(addr, len as usize) {
        Ok(bytes) => Answer::Bytes(bytes),
        Err(error) => failed(error),
    }
}

fn read_many(client: &Client, ranges: &[Range]) -> Answer {
    let mut answer = Vec::new();
    for range in ranges {
        match client.process().read(range.addr, range.len as usize) {
            Ok(bytes) => {
                answer.extend(range.len.to_le_bytes());
                answer.extend(bytes);
            }
            Err(ReadError::Unreadable) => answer.extend(NOT_READ.to_le_bytes()),
            // The client has ended, so nothing more can be read of it.
            Err(error) => return failed(error),
        }
    }
    Answer::Bytes(answer)
}

/// A good answer: `ok`, and what the operation gives.
fn ok<const N: usize>(members: [(&'static str, Json); N]) -> Answer {
    let ok = [("ok", Json::Bool(true))];
    Answer::Json(Json::object(ok.into_iter().chain(members)))
}

/// The error answer for a read that failed.
fn failed(error: ReadError) -> Answer {
    match error {
        ReadError::Gone => Answer::error(ErrorWord::Gone, "the game client is no longer there"),
        ReadError::Unreadable => {
            Answer::error(ErrorWord::Unreadable, "Windows could not read this memory")
        }
        ReadError::TooLarge => Answer::error(ErrorWord::TooLarge, "too many bytes in one read"),
    }
}

/// The error answer for an operation that this pipe does not have.
fn unknown() -> Answer {
    Answer::error(ErrorWord::UnknownOp, "this pipe has no such operation")
}

/// The one answer for every process id that is not a client of the caller's own. It does
/// not tell whether there is such a process.
fn not_yours() -> Answer {
    Answer::error(
        ErrorWord::NotAllowed,
        "this is not one of your own game clients",
    )
}

/// The error answer for a caller whose user has no well-formed identifier.
fn nobody() -> Answer {
    Answer::error(ErrorWord::NotAllowed, "this Windows account is not served")
}
