//! What the notice and the Home Assistant part want from outside, made of
//! what this program has: the traits of `ccomem-ports` over the console, the
//! clock and the folder of [`crate::outside`] and [`crate::state`]. The
//! settings file is [`Home::store`], and the web is [`crate::web::HaWeb`].

use crate::outside::{Clock, Console, Heard};
use crate::state::{broken, gone, Home, StateError, Trouble, SETTINGS};
use ccomem_ports::{KeyFile, Store, StoreError};
use ccomem_win_user::{protect, unprotect};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::time::Duration;

/// How long the person has for each answer.
const ANSWER: Duration = Duration::from_secs(10 * 60);

/// The file of the key for Home Assistant.
pub(crate) const KEY_FILE: &str = "ha.bin";

/// The most bytes of that file. A real one has a few hundred.
const KEY_FILE_MOST: u64 = 64 * 1024;

/// The console, for questions that are asked one after the other.
pub struct Asking<'a>(pub &'a dyn Console);

impl Asking<'_> {
    fn heard(&self, heard: Heard) -> Option<String> {
        match heard {
            Heard::Line(line) => Some(line),
            Heard::Nothing | Heard::Closed => None,
        }
    }

    /// Shows a prompt, and leaves what is typed on the same line.
    fn prompt(&self, prompt: &str) {
        self.0.show(format!("{prompt} ").as_bytes());
    }
}

impl ccomem_ports::Console for Asking<'_> {
    fn say(&mut self, text: &str) {
        self.0.say(text);
    }

    fn ask(&mut self, prompt: &str) -> Option<String> {
        self.prompt(prompt);
        self.heard(self.0.hear(ANSWER))
    }

    fn ask_secret(&mut self, prompt: &str) -> Option<String> {
        self.prompt(prompt);
        self.heard(self.0.hear_secret(ANSWER))
    }
}

/// The clock in whole seconds.
pub struct Seconds<'a>(pub &'a dyn Clock);

impl ccomem_ports::Clock for Seconds<'_> {
    fn now(&self) -> u64 {
        self.0.unix_ms() / 1000
    }
}

/// Keeps one thing in the settings file, where the others stay as they are.
pub(crate) fn keep_setting(home: &Home, key: &str, value: Value) -> Result<(), StateError> {
    home.store()?.set(key, Some(value)).map_err(settings_failed)
}

/// What went wrong with that file, as the files of this program say it.
pub(crate) fn settings_failed(error: StoreError) -> StateError {
    match error {
        StoreError::CouldNotRead => broken(SETTINGS),
        StoreError::CouldNotWrite => StateError {
            name: SETTINGS,
            trouble: Trouble::Write,
            code: 0,
        },
    }
}

/// The key for Home Assistant, in `ha.bin`. Windows protects what is in that
/// file, so that only this Windows account can read it.
pub struct HaKeyFile<'a>(pub &'a Home);

impl KeyFile for HaKeyFile<'_> {
    fn load(&self) -> Result<Option<Vec<u8>>, StoreError> {
        let file = match File::open(self.0.place(KEY_FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StoreError::CouldNotRead),
        };
        let mut blob = Vec::new();
        file.take(KEY_FILE_MOST)
            .read_to_end(&mut blob)
            .map_err(|_| StoreError::CouldNotRead)?;
        let secret = unprotect(&blob).map_err(|_| StoreError::CouldNotRead)?;
        Ok(Some(secret))
    }

    fn save(&mut self, secret: &[u8]) -> Result<(), StoreError> {
        let blob = protect(secret).map_err(|_| StoreError::CouldNotWrite)?;
        self.0
            .put(KEY_FILE, &blob)
            .map_err(|_| StoreError::CouldNotWrite)
    }

    fn remove(&mut self) -> Result<(), StoreError> {
        gone(fs::remove_file(self.0.place(KEY_FILE))).map_err(|_| StoreError::CouldNotWrite)
    }
}
