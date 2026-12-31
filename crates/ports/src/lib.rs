//! The few things the CCOmem app needs from outside its own rules, each as a small trait: a
//! person at a console, the settings file, the file that keeps one secret, a web request, and
//! the time. The rules are written against these traits, so they can be tested without a
//! console, a disk, a network or a clock. The real ones are made where the program is put
//! together. The stand-ins for tests are in the module `testkit`.
//!
//! This crate makes no Windows calls and decides nothing itself.

#![forbid(unsafe_code)]

use std::fmt;

use serde_json::Value;

#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

/// The person at a console: text goes out, typed lines come in.
pub trait Console {
    /// Shows a text to the person, on lines of its own. The text may have several lines. An
    /// empty text leaves an empty line.
    fn say(&mut self, text: &str);

    /// Shows a prompt and waits for one typed line, which follows the prompt on the same
    /// line. The prompt may have several lines. Gives the typed line without its line ending,
    /// or `None` when the input has ended and there is nobody left to ask.
    fn ask(&mut self, prompt: &str) -> Option<String>;

    /// The same as `ask`, for a secret. What the person types is not shown on the screen, and
    /// a console never logs it or keeps it.
    fn ask_secret(&mut self, prompt: &str) -> Option<String>;
}

/// The app's settings file, one key at a time.
pub trait Store {
    /// The value kept under a key, or `None` when there is none.
    fn get(&self, key: &str) -> Option<Value>;

    /// Keeps a value under a key. `None` removes the key.
    fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), StoreError>;
}

/// The one file that keeps a secret. The real one keeps the bytes protected by Windows for
/// this Windows user, so that another user of the same PC cannot read them.
pub trait KeyFile {
    /// The secret that is kept, or `None` when none is.
    fn load(&self) -> Result<Option<Vec<u8>>, StoreError>;

    /// Keeps a secret in place of whatever was kept before.
    fn save(&mut self, secret: &[u8]) -> Result<(), StoreError>;

    /// Forgets the secret. Removing when nothing is kept is not an error.
    fn remove(&mut self) -> Result<(), StoreError>;
}

/// Sending one request and reading its answer.
pub trait Web {
    /// Sends `body` as JSON with POST to `address`, and gives the status code and the body of
    /// the answer. It never follows a redirect: an answer that points somewhere else comes
    /// back as it is. `time_limit_ms` is for the whole exchange.
    ///
    /// The address can hold a secret, so nothing may log it or put it into an error.
    fn post_json(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
    ) -> Result<(u16, Vec<u8>), WebFailure>;

    /// The same, for a program that may want to end meanwhile: as soon as `stop` says `true`,
    /// the request may be given up, with [`WebFailure::TimedOut`]. One that cannot be given
    /// up goes on to its end.
    fn post_json_unless(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        let _cannot_be_given_up = stop;
        self.post_json(address, body, time_limit_ms)
    }
}

/// What time it is.
pub trait Clock {
    /// Now, in seconds since the start of 1970 (Unix time).
    fn now(&self) -> u64;
}

/// Why a setting or the secret could not be read or changed. It says only that much: it never
/// holds what was to be read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    /// It is there, but it could not be read.
    CouldNotRead,
    /// It could not be written or removed.
    CouldNotWrite,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StoreError::CouldNotRead => "it could not be read",
            StoreError::CouldNotWrite => "it could not be written",
        })
    }
}

impl std::error::Error for StoreError {}

/// Why a request got no answer. It is one of a few words, and it never holds the address,
/// because the address can hold a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebFailure {
    /// No connection could be made.
    NoConnection,
    /// The time limit passed before the whole answer was there.
    TimedOut,
    /// The answer was larger than the program is willing to read.
    TooLarge,
    /// Anything else.
    Other,
}

impl fmt::Display for WebFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WebFailure::NoConnection => "no connection could be made",
            WebFailure::TimedOut => "the time limit passed",
            WebFailure::TooLarge => "the answer was too large",
            WebFailure::Other => "the request failed",
        })
    }
}

impl std::error::Error for WebFailure {}

#[cfg(test)]
mod tests {
    use super::testkit::{FakeClock, FakeConsole, FakeKeyFile, FakeStore, FakeWeb};
    use super::{Clock, Console, KeyFile, Store, StoreError, Web, WebFailure};

    #[test]
    fn a_store_error_says_what_failed() {
        assert_eq!(StoreError::CouldNotRead.to_string(), "it could not be read");
        assert_eq!(
            StoreError::CouldNotWrite.to_string(),
            "it could not be written"
        );
    }

    #[test]
    fn a_web_failure_is_one_of_four_words() {
        let words = [
            (WebFailure::NoConnection, "no connection could be made"),
            (WebFailure::TimedOut, "the time limit passed"),
            (WebFailure::TooLarge, "the answer was too large"),
            (WebFailure::Other, "the request failed"),
        ];
        for (failure, text) in words {
            assert_eq!(failure.to_string(), text);
        }
    }

    /// Neither kind of error has room for an address, a setting or a secret: each is one of a
    /// few bare words and nothing more.
    #[test]
    fn an_error_is_a_bare_word() {
        assert_eq!(std::mem::size_of::<StoreError>(), 1);
        assert_eq!(std::mem::size_of::<WebFailure>(), 1);
        assert_eq!(format!("{:?}", WebFailure::NoConnection), "NoConnection");
        assert_eq!(format!("{:?}", StoreError::CouldNotWrite), "CouldNotWrite");
    }

    /// The rules take these traits as `dyn` values, so each must be usable that way.
    #[test]
    fn every_trait_works_as_a_dyn_value() {
        fn use_them(
            console: &mut dyn Console,
            store: &mut dyn Store,
            key_file: &mut dyn KeyFile,
            web: &dyn Web,
            clock: &dyn Clock,
        ) -> u64 {
            console.say("Hello.");
            let _ = store.set("seen", Some(clock.now().into()));
            let _ = key_file.save(b"made up");
            let _ = web.post_json("http://127.0.0.1/", b"{}", 1000);
            clock.now()
        }

        let mut console = FakeConsole::new(&[]);
        let mut store = FakeStore::new();
        let mut key_file = FakeKeyFile::new();
        let web = FakeWeb::new();
        let clock = FakeClock::at(1_700_000_000);

        let now = use_them(&mut console, &mut store, &mut key_file, &web, &clock);

        assert_eq!(now, 1_700_000_000);
        assert_eq!(console.said(), ["Hello."]);
        assert_eq!(store.get("seen"), Some(1_700_000_000u64.into()));
        assert_eq!(key_file.kept(), Some(&b"made up"[..]));
        assert_eq!(web.calls().len(), 1);
    }
}
