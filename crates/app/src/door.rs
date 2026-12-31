//! Signed requests to the upload door (PROTOCOL 4).

use crate::address::{AddressError, Door};
use crate::outside::{Clock, PcKey};
use crate::proto::{self, Refusal};
use crate::state::StateError;
use crate::web::{Web, WebError};
use ccomem_win_user::sha256;
use std::cell::Cell;
use std::fmt;

/// Why a signed request came to no answer. Fixed words and whole numbers
/// only, so all of it may be shown and logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorError {
    /// A path that no request can go to.
    Path(AddressError),
    /// Windows could not hash or sign.
    Windows(ccomem_win_user::Error),
    /// The request's number could not be saved, so the request was not sent.
    Number(StateError),
    /// The request was sent, or tried, and no answer came.
    Web(WebError),
}

impl fmt::Display for DoorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DoorError::Path(error) => error.fmt(f),
            DoorError::Windows(error) => error.fmt(f),
            DoorError::Number(error) => error.fmt(f),
            DoorError::Web(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DoorError {}

/// Gives the number of the next request, from the clock in milliseconds.
/// Where the number is kept on disk, it is saved before this returns.
pub type NextNumber<'a> = dyn FnMut(u64) -> Result<u64, StateError> + 'a;

/// Makes a request ready: from the seconds that the door's clock is ahead of
/// this PC's, and this PC's clock in milliseconds, it gives the request's
/// number and its body. The number is saved before this returns.
pub type Prepare<'a> = dyn FnMut(i64, u64) -> Result<(u64, Vec<u8>), StateError> + 'a;

/// The upload door as one key talks to it.
pub struct SignedDoor<'a> {
    web: &'a dyn Web,
    clock: &'a dyn Clock,
    door: &'a Door,
    key: &'a dyn PcKey,
    key_id: String,
    /// Seconds that the door's clock is ahead of this PC's, as far as the
    /// door has said so.
    ahead: Cell<i64>,
}

impl<'a> SignedDoor<'a> {
    pub fn new(
        web: &'a dyn Web,
        clock: &'a dyn Clock,
        door: &'a Door,
        key: &'a dyn PcKey,
    ) -> Result<SignedDoor<'a>, ccomem_win_user::Error> {
        Ok(SignedDoor {
            web,
            clock,
            door,
            key,
            key_id: proto::key_id(&sha256(&key.public())?),
            ahead: Cell::new(0),
        })
    }

    /// The name the service knows this key by.
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    /// Sends one signed request and gives the status and body of its answer.
    ///
    /// After a refusal because of the clock it is sent once more with the
    /// door's time, and after one because of the number once more with a
    /// fresh number. The answer to the last try is the one given back.
    pub fn post(
        &self,
        path: &str,
        body: &[u8],
        next: &mut NextNumber,
    ) -> Result<(u16, Vec<u8>), DoorError> {
        self.post_made(path, &mut |_, clock_ms| {
            Ok((next(clock_ms)?, body.to_vec()))
        })
    }

    /// The same for a body that names the time: it is made anew for each try.
    pub fn post_made(
        &self,
        path: &str,
        prepare: &mut Prepare,
    ) -> Result<(u16, Vec<u8>), DoorError> {
        let (mut clock_tried, mut number_tried) = (false, false);
        loop {
            let (status, answer) = self.post_once(path, prepare)?;
            match proto::refusal(status, &answer) {
                Ok(Refusal::Clock { now }) if !clock_tried => {
                    clock_tried = true;
                    // Both are far below the largest number that has a sign.
                    self.ahead.set(now as i64 - self.pc_time() as i64);
                }
                Ok(Refusal::Number) if !number_tried => number_tried = true,
                _ => return Ok((status, answer)),
            }
        }
    }

    /// This PC's clock in Unix seconds.
    fn pc_time(&self) -> u64 {
        (self.clock.unix_ms() / 1000).min(proto::MAX_WHOLE)
    }

    /// Signs and sends a request once.
    fn post_once(&self, path: &str, prepare: &mut Prepare) -> Result<(u16, Vec<u8>), DoorError> {
        let address = self.door.at(path).map_err(DoorError::Path)?;
        let hash = |data: &[u8]| sha256(data).map_err(DoorError::Windows);
        let ahead = self.ahead.get();
        let time = self.pc_time().saturating_add_signed(ahead);
        let (number, body) = prepare(ahead, self.clock.unix_ms()).map_err(DoorError::Number)?;
        let body_hash = proto::b64u_encode(&hash(&body)?);
        let host = self.door.host_line();
        let text = proto::signed_text("POST", &host, path, &self.key_id, time, number, &body_hash);
        let signature = self
            .key
            .sign(&hash(text.as_bytes())?)
            .map_err(DoorError::Windows)?;
        let (time, number) = (time.to_string(), number.to_string());
        let signature = proto::b64u_encode(&signature);
        let headers = [
            ("Content-Type", "application/json"),
            ("X-CCOmem-Key", self.key_id.as_str()),
            ("X-CCOmem-Time", &time),
            ("X-CCOmem-Number", &number),
            ("X-CCOmem-Body", &body_hash),
            ("X-CCOmem-Sig", &signature),
        ];
        self.web
            .send("POST", &address, &headers, &body)
            .map_err(DoorError::Web)
    }
}
