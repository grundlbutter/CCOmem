//! The operations of both pipes. `docs/LOCAL-API.md` gives each in its sections 3 and 4.

use crate::json::{ErrorWord, Json};
use crate::request::{Range, Request};
use crate::store::{Sid, Store, StoreError};
use crate::world::{BookSource, Client, World};
use crate::{Answer, Handler};
use ccomem_core::mem::Wiped;
use ccomem_win_read::{Caller, ReadError, StopFlag, MAX_ANSWER};
use std::fmt::Write;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Instant;

/// The version of the local API.
const API: u32 = 1;

/// What stands in an answer of `read_many` in place of the length of a range that could not
/// be read.
const NOT_READ: u32 = u32::MAX;

/// The most characters that one region takes in an answer: two numbers of up to 20 digits,
/// two of up to 10, and what stands around them.
const LONGEST_ROW: usize = 72;

/// After how many regions a walk looks at the stop flag again.
const LOOK_EVERY: usize = 1024;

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
    /// Ends an answer that takes long, when the reader stops.
    pub stop: StopFlag,
}

/// Answers the requests of the data pipe.
pub struct DataPipe<'a>(pub &'a Reader);

/// Answers the requests of the raw pipe.
pub struct RawPipe<'a>(pub &'a Reader);

impl Handler for DataPipe<'_> {
    fn came(&self, caller: &Caller) {
        self.0.world.came(caller);
    }

    fn left(&self, caller: &Caller) {
        self.0.world.left(caller, Instant::now());
    }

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
            | Request::Where { .. }
            | Request::Regions { .. }
            | Request::Read { .. }
            | Request::ReadMany { .. } => unknown(),
        }
    }
}

impl Handler for RawPipe<'_> {
    fn came(&self, caller: &Caller) {
        self.0.world.came(caller);
    }

    fn left(&self, caller: &Caller) {
        self.0.world.left(caller, Instant::now());
    }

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
            Request::Where { pid } => with(pid, &places),
            Request::Regions { pid } => with(pid, &|client| regions(client, &self.0.stop)),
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
            ("game_clients", self.game_clients(caller)),
        ])
    }

    /// How it stands with the caller's own game clients.
    fn game_clients(&self, caller: &Caller) -> Json {
        let counts = self.world.counts_of(caller);
        let own_message = counts.own_message.into_iter().map(Json::from).collect();
        Json::object([
            ("seen", Json::from(counts.seen)),
            ("read", Json::from(counts.read)),
            ("no_character", Json::from(counts.no_character)),
            ("unknown_build", Json::from(counts.unknown_build)),
            ("unreadable", Json::from(counts.unreadable)),
            ("stopped", Json::from(counts.stopped)),
            ("refused", Json::from(counts.refused)),
            ("elevated", Json::from(counts.elevated)),
            ("listening", Json::from(counts.listening)),
            ("own_message", Json::Array(own_message)),
        ])
    }

    fn clients(&self, caller: &Caller) -> Answer {
        let one = |client: Arc<Client>| {
            let image = client.shown().and_then(|shown| shown.image);
            let image = image.map(|(stamp, size)| Json::Array(vec![stamp.into(), size.into()]));
            Json::object([
                ("pid", Json::from(client.pid())),
                ("build", Json::from(client.build())),
                ("known", Json::from(client.known())),
                ("image", image.unwrap_or(Json::Null)),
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
                // Also when the list had it already: the last try may not have got as far.
                let kept = self.books.set_skip(user.as_str(), uid, skip);
                if changed {
                    self.world.book_changed(user.as_str());
                }
                if kept {
                    ok([])
                } else {
                    Answer::error(ErrorWord::Busy, "the book could not be saved")
                }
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

/// Where the last look at a client found the own character's record and the receive buffer.
/// This reads nothing.
fn places(client: &Client) -> Answer {
    if !client.process().alive() {
        return failed(ReadError::Gone);
    }
    let shown = client.shown();
    let hex = |address: u64| Json::from(format!("{address:x}"));
    let ring = shown.and_then(|shown| shown.ring);
    ok([
        ("build", Json::from(client.build())),
        (
            "hero",
            Json::from(shown.and_then(|shown| shown.hero).map(hex)),
        ),
        ("ring", Json::from(ring.map(|(start, _)| hex(start)))),
        ("ring_size", Json::from(ring.map(|(_, size)| size))),
    ])
}

/// The regions of a client. Its answer is written while Windows is asked, and the walk ends
/// where the answer would become too large: a client may have any number of regions.
fn regions(client: &Client, stop: &StopFlag) -> Answer {
    let mut rows = String::from("[");
    let mut seen = 0_usize;
    let mut ended = None;
    let walked = client.process().walk(|region| {
        // A flag that cannot be asked counts as set.
        if seen.is_multiple_of(LOOK_EVERY) && stop.is_set() != Ok(false) {
            ended = Some(Answer::error(ErrorWord::Busy, "the reader is stopping"));
            return ControlFlow::Break(());
        }
        seen += 1;
        if !region.in_use() {
            return ControlFlow::Continue(());
        }
        if rows.len() + LONGEST_ROW > MAX_ANSWER {
            ended = Some(Answer::error(
                ErrorWord::TooLarge,
                "the answer is larger than 8 MiB",
            ));
            return ControlFlow::Break(());
        }
        let comma = if rows.len() > 1 { ", " } else { "" };
        let (base, size) = (region.base, region.size);
        let (protect, kind) = (region.protect, region.kind);
        // Writing to a text in memory does not fail.
        let _ = write!(rows, "{comma}[{base}, {size}, {protect}, {kind}]");
        ControlFlow::Continue(())
    });
    if let Some(answer) = ended {
        return answer;
    }
    // A process that has ended may still answer, with no regions at all.
    if walked.is_err() || rows.len() == 1 {
        if !client.process().alive() {
            return failed(ReadError::Gone);
        }
        if walked.is_err() {
            return failed(ReadError::Unreadable);
        }
    }
    rows.push(']');
    ok([("regions", Json::Written(rows))])
}

fn read(client: &Client, addr: u64, len: u32) -> Answer {
    match client.process().read(addr, len as usize) {
        Ok(bytes) => Answer::Bytes(bytes.into()),
        Err(error) => failed(error),
    }
}

fn read_many(client: &Client, ranges: &[Range]) -> Answer {
    let mut answer = Wiped::default();
    for range in ranges {
        match client.process().read(range.addr, range.len as usize) {
            Ok(bytes) => {
                answer.add(&range.len.to_le_bytes());
                answer.add(&Wiped::from(bytes));
            }
            Err(ReadError::Unreadable) => answer.add(&NOT_READ.to_le_bytes()),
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
