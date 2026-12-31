//! Stand-ins for the traits of this crate, for tests. Each does in memory what the real thing
//! does with a console, a disk, a network or a clock, and lets a test look at what happened.
//!
//! None of them shows a secret when it is printed with `{:?}`: not a line that will be typed
//! into a console, not the bytes of a kept secret, not the address or the body of a request.
//! What a program said, asked or put into the settings is shown, so that a test can search it
//! for something that should not be there.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;

use crate::{Clock, Console, KeyFile, Store, StoreError, Web, WebFailure};

/// One use of a [`FakeConsole`], in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A text shown with `say`.
    Said(String),
    /// A prompt shown with `ask`.
    Asked(String),
    /// A prompt shown with `ask_secret`. It is recorded that the secret was asked for, and with
    /// which words: never what was typed.
    AskedSecret(String),
}

/// A console with nobody at it: a test gives it the lines that will be typed, and reads
/// afterwards what was said and asked.
pub struct FakeConsole {
    answers: VecDeque<String>,
    record: Vec<Line>,
}

impl FakeConsole {
    /// A console at which these lines will be typed, one for each question. After the last one
    /// the input has ended.
    pub fn new(answers: &[&str]) -> Self {
        FakeConsole {
            answers: answers.iter().map(|line| line.to_string()).collect(),
            record: Vec::new(),
        }
    }

    /// Everything that was said and asked, in order.
    pub fn record(&self) -> &[Line] {
        &self.record
    }

    /// Every text shown with `say`, in order.
    pub fn said(&self) -> Vec<&str> {
        self.record
            .iter()
            .filter_map(|line| match line {
                Line::Said(text) => Some(text.as_str()),
                Line::Asked(_) | Line::AskedSecret(_) => None,
            })
            .collect()
    }

    /// Every prompt shown with `ask` or `ask_secret`, in order.
    pub fn asked(&self) -> Vec<&str> {
        self.record
            .iter()
            .filter_map(|line| match line {
                Line::Asked(prompt) | Line::AskedSecret(prompt) => Some(prompt.as_str()),
                Line::Said(_) => None,
            })
            .collect()
    }

    /// How many of the lines have not been typed yet.
    pub fn answers_left(&self) -> usize {
        self.answers.len()
    }
}

/// Shows the record, and only the number of lines still to be typed: one of them may be a
/// secret.
impl fmt::Debug for FakeConsole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeConsole")
            .field("record", &self.record)
            .field("answers_left", &self.answers.len())
            .finish()
    }
}

impl Console for FakeConsole {
    fn say(&mut self, text: &str) {
        self.record.push(Line::Said(text.to_string()));
    }

    fn ask(&mut self, prompt: &str) -> Option<String> {
        self.record.push(Line::Asked(prompt.to_string()));
        self.answers.pop_front()
    }

    fn ask_secret(&mut self, prompt: &str) -> Option<String> {
        self.record.push(Line::AskedSecret(prompt.to_string()));
        self.answers.pop_front()
    }
}

/// Settings kept in memory.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FakeStore {
    values: BTreeMap<String, Value>,
    failing: bool,
}

impl FakeStore {
    /// A store with nothing in it.
    pub fn new() -> Self {
        FakeStore::default()
    }

    /// From now on, every `set` fails and changes nothing (`true`), or works again (`false`).
    pub fn fail_writes(&mut self, failing: bool) {
        self.failing = failing;
    }
}

impl Store for FakeStore {
    fn get(&self, key: &str) -> Option<Value> {
        self.values.get(key).cloned()
    }

    fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), StoreError> {
        if self.failing {
            return Err(StoreError::CouldNotWrite);
        }
        match value {
            Some(value) => {
                self.values.insert(key.to_string(), value);
            }
            None => {
                self.values.remove(key);
            }
        }
        Ok(())
    }
}

/// A secret kept in memory.
#[derive(Default)]
pub struct FakeKeyFile {
    secret: Option<Vec<u8>>,
    fail_reads: bool,
    fail_writes: bool,
}

impl FakeKeyFile {
    /// A key file that keeps nothing yet.
    pub fn new() -> Self {
        FakeKeyFile::default()
    }

    /// A key file that already keeps a secret.
    pub fn holding(secret: &[u8]) -> Self {
        FakeKeyFile {
            secret: Some(secret.to_vec()),
            ..FakeKeyFile::default()
        }
    }

    /// What is kept right now, for a test to look at. It works even while reading is failing.
    pub fn kept(&self) -> Option<&[u8]> {
        self.secret.as_deref()
    }

    /// From now on, every `load` fails (`true`), or works again (`false`).
    pub fn fail_reads(&mut self, failing: bool) {
        self.fail_reads = failing;
    }

    /// From now on, every `save` and `remove` fails and changes nothing (`true`), or works
    /// again (`false`).
    pub fn fail_writes(&mut self, failing: bool) {
        self.fail_writes = failing;
    }
}

/// Shows whether a secret is kept, and never the secret.
impl fmt::Debug for FakeKeyFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeKeyFile")
            .field("keeps_a_secret", &self.secret.is_some())
            .field("fail_reads", &self.fail_reads)
            .field("fail_writes", &self.fail_writes)
            .finish()
    }
}

impl KeyFile for FakeKeyFile {
    fn load(&self) -> Result<Option<Vec<u8>>, StoreError> {
        if self.fail_reads {
            return Err(StoreError::CouldNotRead);
        }
        Ok(self.secret.clone())
    }

    fn save(&mut self, secret: &[u8]) -> Result<(), StoreError> {
        if self.fail_writes {
            return Err(StoreError::CouldNotWrite);
        }
        self.secret = Some(secret.to_vec());
        Ok(())
    }

    fn remove(&mut self) -> Result<(), StoreError> {
        if self.fail_writes {
            return Err(StoreError::CouldNotWrite);
        }
        self.secret = None;
        Ok(())
    }
}

/// One request that was given to a [`FakeWeb`].
#[derive(Clone, PartialEq, Eq)]
pub struct Call {
    /// The address the request was to go to. It can hold a secret.
    pub address: String,
    /// The body of the request.
    pub body: Vec<u8>,
    /// The time limit that was asked for.
    pub time_limit_ms: u32,
}

/// Shows the time limit only. The address can hold a secret, and the body holds a person's
/// data, so a test that wants to see them reads the fields.
impl fmt::Debug for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call")
            .field("time_limit_ms", &self.time_limit_ms)
            .finish_non_exhaustive()
    }
}

/// What a [`FakeWeb`] gives back for one request.
type WebAnswer = Result<(u16, Vec<u8>), WebFailure>;

#[derive(Default)]
struct WebState {
    answers: VecDeque<WebAnswer>,
    calls: Vec<Call>,
}

/// A network that is not there: it sends nothing, records every request, and answers with
/// what a test told it to.
#[derive(Default)]
pub struct FakeWeb {
    state: Mutex<WebState>,
}

impl FakeWeb {
    /// A web with no answers. A request for which no answer is left fails with
    /// [`WebFailure::NoConnection`].
    pub fn new() -> Self {
        FakeWeb::default()
    }

    /// The next request that has no answer yet gets this status code and body.
    pub fn answer(&self, status: u16, body: &[u8]) {
        self.state().answers.push_back(Ok((status, body.to_vec())));
    }

    /// The next request that has no answer yet fails in this way.
    pub fn fail(&self, failure: WebFailure) {
        self.state().answers.push_back(Err(failure));
    }

    /// Every request so far, in order.
    pub fn calls(&self) -> Vec<Call> {
        self.state().calls.clone()
    }

    /// How many answers have not been used yet.
    pub fn answers_left(&self) -> usize {
        self.state().answers.len()
    }

    /// The record and the answers. A test that failed while it held them has already failed,
    /// and what it left behind can still be read.
    fn state(&self) -> MutexGuard<'_, WebState> {
        match self.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// Shows how many requests were made and how many answers are left, and nothing of either.
impl fmt::Debug for FakeWeb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.state();
        f.debug_struct("FakeWeb")
            .field("calls", &state.calls.len())
            .field("answers_left", &state.answers.len())
            .finish()
    }
}

impl Web for FakeWeb {
    fn post_json(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        let mut state = self.state();
        state.calls.push(Call {
            address: address.to_string(),
            body: body.to_vec(),
            time_limit_ms,
        });
        match state.answers.pop_front() {
            Some(answer) => answer,
            None => Err(WebFailure::NoConnection),
        }
    }
}

/// A clock that shows the time a test gives it.
#[derive(Debug, Default)]
pub struct FakeClock {
    now: AtomicU64,
}

impl FakeClock {
    /// A clock that shows this time, in Unix seconds.
    pub fn at(now: u64) -> Self {
        FakeClock {
            now: AtomicU64::new(now),
        }
    }

    /// Makes the clock show this time.
    pub fn set(&self, now: u64) {
        self.now.store(now, Ordering::SeqCst);
    }

    /// Moves the clock forward by this many seconds. It stops at the largest time there is.
    pub fn advance(&self, seconds: u64) {
        let later = self.now().saturating_add(seconds);
        self.set(later);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Call, FakeClock, FakeConsole, FakeKeyFile, FakeStore, FakeWeb, Line};
    use crate::{Clock, Console, KeyFile, Store, StoreError, Web, WebFailure};

    /// A made-up secret. It is put together when the test runs, so it is written out nowhere.
    fn secret() -> String {
        "sesame-".repeat(4)
    }

    /// True when a printed value holds the secret, as text or as a list of byte values, however
    /// the list is laid out.
    fn shows(printed: &str, secret: &str) -> bool {
        let packed: String = printed.split_whitespace().collect();
        let byte_values: Vec<String> = secret.bytes().map(|byte| byte.to_string()).collect();
        packed.contains(secret) || packed.contains(&byte_values.join(","))
    }

    #[test]
    fn the_search_finds_text_and_byte_values() {
        let secret = secret();

        assert!(shows(&format!("key: {secret}"), &secret));
        assert!(shows(&format!("{:?}", secret.as_bytes()), &secret));
        assert!(shows(
            &format!("{:#?}", secret.as_bytes().to_vec()),
            &secret
        ));
        assert!(!shows("key: not shown", &secret));
    }

    /// After the last line the input has ended, for a plain question and for a secret one.
    #[test]
    fn a_console_gives_its_lines_then_ends() {
        let mut console = FakeConsole::new(&["first", "second"]);

        assert_eq!(console.answers_left(), 2);
        assert_eq!(console.ask("One?"), Some("first".to_string()));
        assert_eq!(console.ask_secret("Two?"), Some("second".to_string()));
        assert_eq!(console.answers_left(), 0);
        assert_eq!(console.ask("Three?"), None);
        assert_eq!(console.ask_secret("Four?"), None);
    }

    #[test]
    fn a_console_records_said_and_asked() {
        let mut console = FakeConsole::new(&["Alpha"]);

        console.say("Hello.");
        let _ = console.ask("Which character?");
        console.say("Two\nlines.");
        let _ = console.ask("Anything else?");

        assert_eq!(
            console.record(),
            [
                Line::Said("Hello.".to_string()),
                Line::Asked("Which character?".to_string()),
                Line::Said("Two\nlines.".to_string()),
                Line::Asked("Anything else?".to_string()),
            ]
        );
        assert_eq!(console.said(), ["Hello.", "Two\nlines."]);
        assert_eq!(console.asked(), ["Which character?", "Anything else?"]);
    }

    /// For a secret it records that it was asked, and with which words: never what was typed.
    #[test]
    fn a_console_never_records_a_secret() {
        let secret = secret();
        let mut console = FakeConsole::new(&["homeassistant.local", &secret]);

        let _ = console.ask("Address?");
        assert_eq!(console.ask_secret("Key?"), Some(secret.clone()));

        assert_eq!(
            console.record(),
            [
                Line::Asked("Address?".to_string()),
                Line::AskedSecret("Key?".to_string()),
            ]
        );
        assert_eq!(console.asked(), ["Address?", "Key?"]);
        assert!(!shows(&format!("{console:?} {console:#?}"), &secret));
    }

    /// A line that waits to be typed may be a secret, so printing the console does not show it.
    #[test]
    fn a_console_hides_lines_not_typed_yet() {
        let secret = secret();
        let console = FakeConsole::new(&["a plain line", &secret]);

        let shown = format!("{console:?}");

        assert!(!shows(&shown, &secret));
        assert!(!shown.contains("a plain line"));
        assert!(shown.contains("answers_left: 2"), "{shown}");
    }

    /// What was said is printed, so that a test can search it for a secret that got out.
    #[test]
    fn a_console_shows_what_it_recorded() {
        let mut console = FakeConsole::new(&[]);
        console.say("The key is made-up-key.");

        assert!(format!("{console:?}").contains("made-up-key"));
    }

    #[test]
    fn a_store_keeps_a_value_under_its_key() {
        let mut store = FakeStore::new();
        assert_eq!(store.get("consent"), None);

        assert_eq!(store.set("consent", Some(json!({"agreed": true}))), Ok(()));
        assert_eq!(store.set("site", Some(json!("example.com"))), Ok(()));

        assert_eq!(store.get("consent"), Some(json!({"agreed": true})));
        assert_eq!(store.get("site"), Some(json!("example.com")));
        assert_eq!(store.get("other"), None);
    }

    #[test]
    fn a_store_replaces_and_none_removes() {
        let mut store = FakeStore::new();
        assert_eq!(store.set("level", Some(json!(1))), Ok(()));
        assert_eq!(store.set("level", Some(json!(2))), Ok(()));
        assert_eq!(store.get("level"), Some(json!(2)));

        assert_eq!(store.set("level", None), Ok(()));
        assert_eq!(store.get("level"), None);
        assert_eq!(store.set("level", None), Ok(()));
    }

    #[test]
    fn a_failing_store_changes_nothing() {
        let mut store = FakeStore::new();
        assert_eq!(store.set("level", Some(json!(1))), Ok(()));

        store.fail_writes(true);

        assert_eq!(
            store.set("level", Some(json!(2))),
            Err(StoreError::CouldNotWrite)
        );
        assert_eq!(store.set("level", None), Err(StoreError::CouldNotWrite));
        assert_eq!(
            store.set("new", Some(json!(true))),
            Err(StoreError::CouldNotWrite)
        );
        assert_eq!(store.get("level"), Some(json!(1)));
        assert_eq!(store.get("new"), None);

        store.fail_writes(false);
        assert_eq!(store.set("level", Some(json!(3))), Ok(()));
        assert_eq!(store.get("level"), Some(json!(3)));
    }

    /// The settings are printed, so that a test can search them for a secret that got in.
    #[test]
    fn a_store_shows_what_it_holds() {
        let mut store = FakeStore::new();
        assert_eq!(store.set("name", Some(json!("Alpha"))), Ok(()));

        assert!(format!("{store:?}").contains("Alpha"));
    }

    #[test]
    fn a_key_file_keeps_one_secret() {
        let mut file = FakeKeyFile::new();
        assert_eq!(file.load(), Ok(None));
        assert_eq!(file.kept(), None);

        assert_eq!(file.save(b"first"), Ok(()));
        assert_eq!(file.load(), Ok(Some(b"first".to_vec())));

        assert_eq!(file.save(b"second"), Ok(()));
        assert_eq!(file.load(), Ok(Some(b"second".to_vec())));
        assert_eq!(file.kept(), Some(&b"second"[..]));

        assert_eq!(file.remove(), Ok(()));
        assert_eq!(file.load(), Ok(None));
        assert_eq!(file.remove(), Ok(()));
    }

    #[test]
    fn a_key_file_can_start_with_a_secret() {
        let file = FakeKeyFile::holding(b"made up");

        assert_eq!(file.load(), Ok(Some(b"made up".to_vec())));
    }

    /// Told to fail writing, it refuses to save and to remove, and keeps what it had.
    #[test]
    fn a_key_file_failing_writes_keeps_all() {
        let mut file = FakeKeyFile::holding(b"kept");
        file.fail_writes(true);

        assert_eq!(file.save(b"other"), Err(StoreError::CouldNotWrite));
        assert_eq!(file.remove(), Err(StoreError::CouldNotWrite));
        assert_eq!(file.load(), Ok(Some(b"kept".to_vec())));

        file.fail_writes(false);
        assert_eq!(file.remove(), Ok(()));
        assert_eq!(file.load(), Ok(None));
    }

    /// Told to fail reading, it still keeps its secret and can still be written.
    #[test]
    fn a_key_file_failing_reads_keeps_all() {
        let mut file = FakeKeyFile::holding(b"kept");
        file.fail_reads(true);

        assert_eq!(file.load(), Err(StoreError::CouldNotRead));
        assert_eq!(file.kept(), Some(&b"kept"[..]));
        assert_eq!(file.save(b"new"), Ok(()));

        file.fail_reads(false);
        assert_eq!(file.load(), Ok(Some(b"new".to_vec())));
    }

    #[test]
    fn a_key_file_does_not_show_its_secret() {
        let secret = secret();
        let file = FakeKeyFile::holding(secret.as_bytes());

        let shown = format!("{file:?} {file:#?}");

        assert!(!shows(&shown, &secret));
        assert!(shown.contains("keeps_a_secret: true"), "{shown}");
    }

    #[test]
    fn a_web_records_and_answers_in_order() {
        let web = FakeWeb::new();
        web.answer(200, br#"{"ok": true}"#);
        web.fail(WebFailure::TimedOut);
        web.answer(404, b"");
        assert_eq!(web.answers_left(), 3);

        let first = web.post_json("http://127.0.0.1:8123/one", b"{\"n\": 1}", 5000);
        let second = web.post_json("http://127.0.0.1:8123/two", b"{\"n\": 2}", 250);
        let third = web.post_json("http://127.0.0.1:8123/three", b"", 1);

        assert_eq!(first, Ok((200, br#"{"ok": true}"#.to_vec())));
        assert_eq!(second, Err(WebFailure::TimedOut));
        assert_eq!(third, Ok((404, Vec::new())));
        assert_eq!(web.answers_left(), 0);

        let calls = web.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].address, "http://127.0.0.1:8123/one");
        assert_eq!(calls[0].body, b"{\"n\": 1}");
        assert_eq!(calls[0].time_limit_ms, 5000);
        assert_eq!(calls[1].address, "http://127.0.0.1:8123/two");
        assert_eq!(calls[1].time_limit_ms, 250);
        assert_eq!(calls[2].address, "http://127.0.0.1:8123/three");
        assert_eq!(calls[2].body, b"");
    }

    /// It still records the request.
    #[test]
    fn a_web_with_no_answer_has_no_connection() {
        let web = FakeWeb::new();

        let answer = web.post_json("http://127.0.0.1/", b"{}", 1000);

        assert_eq!(answer, Err(WebFailure::NoConnection));
        assert_eq!(web.calls().len(), 1);
    }

    /// Printing a web or its calls shows neither. The address can hold a key.
    #[test]
    fn a_web_shows_no_address_and_no_body() {
        let secret = secret();
        let address = format!("http://homeassistant.local:8123/made-up/{secret}");
        let body = format!("{{\"note\": \"{secret}\"}}");
        let web = FakeWeb::new();
        web.answer(200, body.as_bytes());
        let _ = web.post_json(&address, body.as_bytes(), 1000);
        web.answer(200, body.as_bytes());

        let calls = web.calls();
        let shown = format!("{web:?} {web:#?} {calls:?} {calls:#?}");

        assert_eq!(calls[0].address, address);
        assert!(!shows(&shown, &secret));
        assert!(!shown.contains("homeassistant"));
        assert!(shown.contains("time_limit_ms: 1000"), "{shown}");
    }

    /// A web can be used from another thread. If a thread fails while it holds the record,
    /// the web can still be read and used afterwards.
    #[test]
    fn a_web_can_be_read_after_a_failure() {
        let web = FakeWeb::new();
        web.answer(200, b"{}");

        let failed = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _held = web.state();
                    // This fails the thread without printing anything.
                    std::panic::resume_unwind(Box::new("made to fail"));
                })
                .join()
        });

        assert!(failed.is_err());
        assert_eq!(web.answers_left(), 1);
        assert_eq!(
            web.post_json("http://127.0.0.1/", b"{}", 1000),
            Ok((200, b"{}".to_vec()))
        );
        assert_eq!(web.calls().len(), 1);
        assert!(format!("{web:?}").contains("calls: 1"));
    }

    #[test]
    fn calls_are_equal_when_all_parts_are() {
        let call = Call {
            address: "http://127.0.0.1/".to_string(),
            body: b"{}".to_vec(),
            time_limit_ms: 1000,
        };
        assert_eq!(call, call.clone());

        let mut other = call.clone();
        other.address.push('x');
        assert_ne!(call, other);

        let mut other = call.clone();
        other.body.push(b' ');
        assert_ne!(call, other);

        let mut other = call.clone();
        other.time_limit_ms = 2000;
        assert_ne!(call, other);
    }

    #[test]
    fn a_clock_shows_the_time_it_was_given() {
        let clock = FakeClock::at(1_700_000_000);
        assert_eq!(clock.now(), 1_700_000_000);

        clock.set(1_700_000_060);
        assert_eq!(clock.now(), 1_700_000_060);

        clock.advance(30);
        assert_eq!(clock.now(), 1_700_000_090);
    }

    #[test]
    fn a_clock_stops_at_the_largest_time() {
        let clock = FakeClock::at(u64::MAX - 1);

        clock.advance(10);

        assert_eq!(clock.now(), u64::MAX);
    }
}
