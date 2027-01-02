//! What a person does about Home Assistant: setting it up, testing it, and turning it off;
//! and reading what was set up, for the program that sends.
//!
//! Two things are kept. The address is in the settings under the key `ha`, as
//! `{"address": "...", "on": true}`. The key is in the [`KeyFile`] and nowhere else. No
//! outcome of a command and no line that is shown holds the key.

use ccomem_ports::{Console, KeyFile, Store, StoreError, Web, WebFailure};
use serde_json::{json, Value};

use crate::answer::Verdict;
use crate::message::test_message;
use crate::sender::{post, TIME_LIMIT_MS};
use crate::target::{
    pasted, refused_address, webhook, BadAddress, BadKey, HaAddress, HaKey, Target,
};

/// The key in the settings under which the address is kept.
const SETTING: &str = "ha";

/// The address that Home Assistant has in most homes.
pub const USUAL_ADDRESS: &str = "http://homeassistant.local:8123";

/// How often a person is asked for the address, and for the key, before the setup ends.
const TRIES: usize = 3;

const WHAT_IT_SENDS: &str = "This sends the names, levels and silver of your characters, who is \
     online, and your totals to the Home Assistant whose address you give.";
const WHAT_IT_NEEDS: &str = "It needs the Classic Conquer integration there, which shows a key.";
/// Said when the address starts with `http://`, before anything is sent there or kept.
const NOT_ENCRYPTED: &str = "This address is not encrypted: whoever can listen in the network can \
     read the messages and the key. On a PC that you take along to other networks, use an https \
     address, or run ccomem ha off before you leave.";
const KEY_QUESTION: &str = "The key the integration shows (it is not shown as you type):";
const CONNECTED: &str = "Connected. The sensors appear in Home Assistant with the first message.";
const TEST_TAKEN: &str = "Home Assistant took the test message. The connection works.";
const SOMETHING_ELSE: &str = "Something else answered. Is the key right, and is the integration \
     set up? Use the address of Home Assistant inside your network, not a remote one.";
const NOT_SET_UP: &str = "Home Assistant is not set up: run ccomem ha setup";
const OFF: &str = "Home Assistant is off. The key was removed from this PC.";
const NOTHING_SAVED: &str = "Nothing was saved.";

/// How [`ha_setup`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupOutcome {
    /// The test message was taken, and the address and the key are saved.
    Connected,
    /// The input ended before everything was answered. Nothing was saved.
    Ended,
    /// No address that was typed could be taken. This is why the last one was refused.
    /// Nothing was saved.
    BadAddress(BadAddress),
    /// No key that was typed could be taken. Nothing was saved.
    BadKey,
    /// The test message was answered, but not taken. Nothing was saved. Where something else
    /// answered, the key is not known there.
    NotTaken(Verdict),
    /// The same, and the address is not one of the person's own network. Home Assistant gives
    /// that answer to a right key too when the message comes from outside. Nothing was saved.
    FromOutside,
    /// The test message got no answer. Nothing was saved.
    NoAnswer(WebFailure),
    /// The test message was taken, but the address or the key could not be saved.
    NotSaved(StoreError),
}

/// How [`ha_test`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestOutcome {
    /// Nothing is set up, or what is saved is not valid any more. Nothing was sent.
    NotSetUp,
    /// The key could not be read. Nothing was sent.
    NotRead(StoreError),
    /// The test message was answered in this way.
    Answered(Verdict),
    /// The test message got no answer.
    NoAnswer(WebFailure),
}

/// How [`ha_off`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffOutcome {
    /// Neither an address nor a key is kept any more.
    Off,
    /// The address or the key could not be removed.
    NotRemoved(StoreError),
}

/// `ccomem ha setup`: asks for the address of the person's Home Assistant and for the key of
/// its integration, sends the test message there, and saves both only when it was taken.
///
/// A refused address or key is explained and asked for again, three times at most. In place
/// of the key, the whole webhook address may be pasted; its address then counts, and not the
/// one given before.
pub fn ha_setup(
    console: &mut dyn Console,
    web: &dyn Web,
    store: &mut dyn Store,
    keyfile: &mut dyn KeyFile,
) -> SetupOutcome {
    console.say(WHAT_IT_SENDS);
    console.say(WHAT_IT_NEEDS);
    let (address, key) = match asked(console) {
        Ok(both) => both,
        Err(outcome) => {
            console.say(NOTHING_SAVED);
            return outcome;
        }
    };

    if address.as_str().starts_with("http://") {
        console.say(NOT_ENCRYPTED);
    }
    console.say(&format!("Sending a test message to {address}"));
    let result = try_out(web, &address, &key);
    if result != Ok(Verdict::Taken) {
        console.say(&told(&result));
        console.say(NOTHING_SAVED);
        return not_taken(&address, result);
    }
    match keep(&address, &key, store, keyfile) {
        Ok(()) => {
            console.say(CONNECTED);
            SetupOutcome::Connected
        }
        Err((error, left)) => {
            console.say(&format!(
                "The connection works, but it could not be saved. {left}"
            ));
            SetupOutcome::NotSaved(error)
        }
    }
}

/// Sends the test message to this address with this key.
pub(crate) fn try_out(
    web: &dyn Web,
    address: &HaAddress,
    key: &HaKey,
) -> Result<Verdict, WebFailure> {
    post(web, &webhook(address, key), &test_message(), TIME_LIMIT_MS)
}

/// How a setup ends whose test message was not taken.
pub(crate) fn not_taken(address: &HaAddress, result: Result<Verdict, WebFailure>) -> SetupOutcome {
    match result {
        Ok(Verdict::SomethingElseAnswered) if !address.is_at_home() => SetupOutcome::FromOutside,
        Ok(verdict) => SetupOutcome::NotTaken(verdict),
        Err(failure) => SetupOutcome::NoAnswer(failure),
    }
}

/// Saves the address and the key. When that fails, things are as they were before, and the
/// error comes with a sentence that says how they are.
pub(crate) fn keep(
    address: &HaAddress,
    key: &HaKey,
    store: &mut dyn Store,
    keyfile: &mut dyn KeyFile,
) -> Result<(), (StoreError, &'static str)> {
    // What is kept now, so that it can be put back.
    let before = keyfile.load();
    let setting = json!({"address": address.as_str(), "on": true});
    keyfile
        .save(key.expose().as_bytes())
        .and_then(|()| store.set(SETTING, Some(setting)))
        .map_err(|error| (error, put_back(keyfile, before)))
}

/// Asks for the address and the key. Gives how the setup ended when there is no good answer.
fn asked(console: &mut dyn Console) -> Result<(HaAddress, HaKey), SetupOutcome> {
    let question = format!("Address of your Home Assistant [{USUAL_ADDRESS}]:");
    let mut address = Err(SetupOutcome::Ended);
    for _ in 0..TRIES {
        let typed = console.ask(&question).ok_or(SetupOutcome::Ended)?;
        let typed = match typed.trim() {
            "" => USUAL_ADDRESS,
            typed => typed,
        };
        match HaAddress::parse(typed) {
            Ok(good) => {
                address = Ok(good);
                break;
            }
            Err(why) => {
                console.say(&format!("That address cannot be used: {why}."));
                address = Err(SetupOutcome::BadAddress(why));
            }
        }
    }
    let address = address?;

    for _ in 0..TRIES {
        let typed = console
            .ask_secret(KEY_QUESTION)
            .ok_or(SetupOutcome::Ended)?;
        if let Some(both) = pasted(&typed) {
            return Ok(both);
        }
        if let Some(why) = refused_address(&typed) {
            console.say(&format!("The address in that cannot be used: {why}."));
            continue;
        }
        match HaKey::parse(&typed) {
            Ok(key) => return Ok((address, key)),
            Err(BadKey) => console.say(&format!(
                "That key cannot be used: {BadKey}. The whole webhook address can be pasted \
                 too, if its own address can be used."
            )),
        }
    }
    Err(SetupOutcome::BadKey)
}

/// Puts the key file back to what it kept before a setup that could not be saved, so that a
/// key never stays without its address. Without a key from before, the file is removed. Gives
/// a sentence that says how things are now.
fn put_back(
    keyfile: &mut dyn KeyFile,
    before: Result<Option<Vec<u8>>, StoreError>,
) -> &'static str {
    if before.is_ok() && keyfile.load() == before {
        return NOTHING_SAVED;
    }
    if let Ok(Some(secret)) = &before {
        if keyfile.save(secret).is_ok() {
            return NOTHING_SAVED;
        }
    }
    match (keyfile.remove(), before) {
        (Ok(()), Ok(None)) => NOTHING_SAVED,
        (Ok(()), _) => NOT_SET_UP,
        (Err(_), _) => "The key may still be on this PC: run ccomem ha off to remove it.",
    }
}

/// `ccomem ha test`: sends the test message to what is saved and says in one line what came
/// of it.
pub fn ha_test(
    console: &mut dyn Console,
    web: &dyn Web,
    store: &dyn Store,
    keyfile: &dyn KeyFile,
) -> TestOutcome {
    let target = match saved(store, keyfile) {
        Ok(Some(target)) => target,
        Ok(None) => {
            console.say(NOT_SET_UP);
            return TestOutcome::NotSetUp;
        }
        Err(error) => {
            console.say(&format!(
                "The key is on this PC, but {error}: run ccomem ha setup again"
            ));
            return TestOutcome::NotRead(error);
        }
    };
    let result = post(web, &target, &test_message(), TIME_LIMIT_MS);
    console.say(&told(&result));
    match result {
        Ok(verdict) => TestOutcome::Answered(verdict),
        Err(failure) => TestOutcome::NoAnswer(failure),
    }
}

/// `ccomem ha off`: removes the key and the address from this PC. It is no error when there
/// is nothing to remove. When one of the two cannot be removed, the other one still is.
pub fn ha_off(
    console: &mut dyn Console,
    store: &mut dyn Store,
    keyfile: &mut dyn KeyFile,
) -> OffOutcome {
    let key = keyfile.remove();
    let setting = store.set(SETTING, None);
    let (text, outcome) = match (key, setting) {
        (Ok(()), Ok(())) => (OFF, OffOutcome::Off),
        (Ok(()), Err(error)) => (
            "Home Assistant is off and the key was removed from this PC, but the address could \
             not be removed from the settings. Run ccomem ha off again.",
            OffOutcome::NotRemoved(error),
        ),
        (Err(error), Ok(())) => (
            "Home Assistant is off, but the key could not be removed from this PC. Run ccomem \
             ha off again.",
            OffOutcome::NotRemoved(error),
        ),
        (Err(error), Err(_)) => (
            "Neither the key nor the address could be removed from this PC, so Home Assistant may \
             still be on. Run ccomem ha off again.",
            OffOutcome::NotRemoved(error),
        ),
    };
    console.say(text);
    outcome
}

/// Where the messages go, for the program that sends them. `None` when Home Assistant is off
/// or was never set up, and when what is saved cannot be read or is not valid any more.
pub fn load(store: &dyn Store, keyfile: &dyn KeyFile) -> Option<Target> {
    saved(store, keyfile).ok().flatten()
}

/// What is saved, read as strictly as what a person types. The key file is looked at only
/// when there is a good address. The error is one of the key file.
fn saved(store: &dyn Store, keyfile: &dyn KeyFile) -> Result<Option<Target>, StoreError> {
    let Some(address) = saved_address(store) else {
        return Ok(None);
    };
    let secret = keyfile.load()?;
    let key = secret.and_then(|bytes| HaKey::parse(std::str::from_utf8(&bytes).ok()?).ok());
    Ok(key.map(|key| webhook(&address, &key)))
}

/// The address that is saved, when Home Assistant is on and the address is a good one.
pub(crate) fn saved_address(store: &dyn Store) -> Option<HaAddress> {
    let setting = store.get(SETTING)?;
    if setting.get("on") != Some(&Value::Bool(true)) {
        return None;
    }
    HaAddress::parse(setting.get("address")?.as_str()?).ok()
}

/// What came of a test message, in one plain line.
fn told(result: &Result<Verdict, WebFailure>) -> String {
    match result {
        Ok(Verdict::Taken) => TEST_TAKEN.to_string(),
        Ok(Verdict::SomethingElseAnswered) | Err(WebFailure::TooLarge) => {
            SOMETHING_ELSE.to_string()
        }
        Ok(Verdict::Refused(reason)) if reason.is_empty() => {
            "Home Assistant refused the test message and gave no reason.".to_string()
        }
        Ok(Verdict::Refused(reason)) => {
            format!("Home Assistant refused the test message. Its reason: {reason}")
        }
        Ok(Verdict::Fault) => {
            "There is a fault in Home Assistant or in front of it. Is it still starting? Try \
             again in a minute."
                .to_string()
        }
        Ok(Verdict::Other(status)) => format!(
            "The answer was status {status}, which the integration never gives. Is the address \
             right?"
        ),
        Err(failure) => format!(
            "Home Assistant could not be reached: {failure}. Is the address right, and is Home \
             Assistant running?"
        ),
    }
}

#[cfg(test)]
mod tests {
    use ccomem_ports::testkit::{FakeConsole, FakeKeyFile, FakeStore, FakeWeb, Line};
    use ccomem_ports::{KeyFile, Store, StoreError, WebFailure};
    use serde_json::{json, Value};

    use super::{ha_off, ha_setup, ha_test, load, OffOutcome, SetupOutcome, TestOutcome};
    use crate::{BadAddress, Verdict};

    const USUAL: &str = "http://homeassistant.local:8123";
    const TAKEN: &[u8] = br#"{"ok": true, "integration": "cco", "format": 1}"#;
    const ADDRESS_QUESTION: &str =
        "Address of your Home Assistant [http://homeassistant.local:8123]:";
    const KEY_QUESTION: &str = "The key the integration shows (it is not shown as you type):";
    const SOMETHING_ELSE: &str = "Something else answered. Is the key right, and is the \
        integration set up? Use the address of Home Assistant inside your network, not a \
        remote one.";
    const NOT_SET_UP: &str = "Home Assistant is not set up: run ccomem ha setup";

    /// A made-up key, put together when a test runs.
    fn secret() -> String {
        "Zq7-xK_2".repeat(4)
    }

    /// Another one.
    fn old_secret() -> String {
        "b5T_w9-L".repeat(3)
    }

    /// One PC with everything a command works with.
    struct Pc {
        web: FakeWeb,
        store: FakeStore,
        keyfile: FakeKeyFile,
        /// Everything that was printed or could be, over all commands.
        printed: String,
    }

    impl Pc {
        fn new() -> Pc {
            Pc {
                web: FakeWeb::new(),
                store: FakeStore::new(),
                keyfile: FakeKeyFile::new(),
                printed: String::new(),
            }
        }

        /// A PC on which Home Assistant is set up, with the old key.
        fn set_up() -> Pc {
            let mut pc = Pc::new();
            let setting = json!({"address": "https://example.com", "on": true});
            pc.store.set("ha", Some(setting)).expect("a store");
            pc.keyfile = FakeKeyFile::holding(old_secret().as_bytes());
            pc
        }

        fn setup(&mut self, typed: &[&str]) -> (SetupOutcome, FakeConsole) {
            let mut console = FakeConsole::new(typed);
            let outcome = ha_setup(&mut console, &self.web, &mut self.store, &mut self.keyfile);
            self.check(&format!("{outcome:?} {outcome:#?}"), &console);
            (outcome, console)
        }

        fn test(&mut self) -> (TestOutcome, Vec<String>) {
            let mut console = FakeConsole::new(&[]);
            let outcome = ha_test(&mut console, &self.web, &self.store, &self.keyfile);
            self.check(&format!("{outcome:?}"), &console);
            assert!(console.asked().is_empty());
            (
                outcome,
                console.said().iter().map(|s| s.to_string()).collect(),
            )
        }

        fn off(&mut self) -> (OffOutcome, Vec<String>) {
            let mut console = FakeConsole::new(&[]);
            let outcome = ha_off(&mut console, &mut self.store, &mut self.keyfile);
            self.check(&format!("{outcome:?}"), &console);
            assert!(console.asked().is_empty());
            (
                outcome,
                console.said().iter().map(|s| s.to_string()).collect(),
            )
        }

        /// Holds after every command: neither key is in what was shown, in the outcome or in
        /// the settings, not even a piece of it, and every request had the right time limit
        /// and body.
        fn check(&mut self, outcome: &str, console: &FakeConsole) {
            self.printed += &format!("{outcome} {console:?} {:?}\n", self.store);
            for key in [secret(), old_secret()] {
                assert!(!self.printed.contains(&key[..8]), "{}", self.printed);
            }
            for call in self.web.calls() {
                assert_eq!(call.time_limit_ms, 10_000);
                assert_eq!(call.body, br#"{"format":1,"test":true}"#);
            }
        }

        fn addresses(&self) -> Vec<String> {
            self.web.calls().into_iter().map(|c| c.address).collect()
        }

        fn nothing_kept(&self) -> bool {
            self.store.get("ha").is_none() && self.keyfile.kept().is_none()
        }

        /// Whether everything is as [`Pc::set_up`] made it.
        fn as_set_up(&self) -> bool {
            self.store.get("ha") == Some(json!({"address": "https://example.com", "on": true}))
                && self.keyfile.kept() == Some(old_secret().as_bytes())
        }
    }

    #[test]
    fn setup_with_the_usual_address() {
        let mut pc = Pc::new();
        pc.web.answer(200, TAKEN);

        let (outcome, console) = pc.setup(&["", &secret()]);

        assert_eq!(outcome, SetupOutcome::Connected);
        let said = |text: &str| Line::Said(text.to_string());
        assert_eq!(
            console.record(),
            [
                said(
                    "This sends the names, levels and silver of your characters, who is online, \
                     and your totals to the Home Assistant whose address you give."
                ),
                said("It needs the Classic Conquer integration there, which shows a key."),
                Line::Asked(ADDRESS_QUESTION.to_string()),
                Line::AskedSecret(KEY_QUESTION.to_string()),
                said(
                    "This address is not encrypted: whoever can listen in the network can read \
                     the messages and the key. On a PC that you take along to other networks, \
                     use an https address, or run ccomem ha off before you leave."
                ),
                said("Sending a test message to http://homeassistant.local:8123"),
                said("Connected. The sensors appear in Home Assistant with the first message."),
            ]
        );
        assert_eq!(
            pc.addresses(),
            [format!("{USUAL}/api/webhook/{}", secret())]
        );
        assert_eq!(
            pc.store.get("ha"),
            Some(json!({"address": USUAL, "on": true}))
        );
        assert_eq!(pc.keyfile.kept(), Some(secret().as_bytes()));
        let target = load(&pc.store, &pc.keyfile).expect("what was set up");
        assert_eq!(target.expose(), pc.addresses()[0]);
    }

    #[test]
    fn setup_with_a_typed_address() {
        let mut pc = Pc::new();
        pc.web.answer(200, TAKEN);
        let (outcome, console) = pc.setup(&[" HTTPS://Example.com/ ", &format!(" {} ", secret())]);
        assert_eq!(outcome, SetupOutcome::Connected);
        assert!(!console.said().iter().any(|text| text.contains("encrypted")));
        assert_eq!(
            pc.addresses(),
            [format!("https://example.com/api/webhook/{}", secret())]
        );
        assert_eq!(
            pc.store.get("ha"),
            Some(json!({"address": "https://example.com", "on": true}))
        );
        assert_eq!(pc.keyfile.kept(), Some(secret().as_bytes()));
    }

    #[test]
    fn a_refused_address_is_asked_again() {
        let mut pc = Pc::new();
        pc.web.answer(200, TAKEN);
        let (outcome, console) = pc.setup(&["http://example.com", "nas", "", &secret()]);
        assert_eq!(outcome, SetupOutcome::Connected);
        assert_eq!(
            console.asked(),
            [
                ADDRESS_QUESTION,
                ADDRESS_QUESTION,
                ADDRESS_QUESTION,
                KEY_QUESTION
            ]
        );
        assert!(console.said()[2].contains("https://"), "{console:?}");
        assert!(console.said()[3].contains("must start with http://"));
    }

    #[test]
    fn an_address_refused_three_times_ends_it() {
        let mut pc = Pc::new();
        let (outcome, console) = pc.setup(&["nas", "ftp://nas", "http://example.com", "", "x"]);
        assert_eq!(outcome, SetupOutcome::BadAddress(BadAddress::NeedsHttps));
        assert_eq!(console.asked(), [ADDRESS_QUESTION; 3]);
        assert_eq!(console.said().last(), Some(&"Nothing was saved."));
        assert!(pc.addresses().is_empty() && pc.nothing_kept());
    }

    #[test]
    fn a_webhook_address_as_the_key() {
        let mut pc = Pc::new();
        pc.web.answer(200, TAKEN);
        let whole = format!("https://example.com:8443/api/webhook/{}", secret());
        let (outcome, console) = pc.setup(&["", &whole]);
        assert_eq!(outcome, SetupOutcome::Connected);
        assert_eq!(pc.addresses(), [whole]);
        assert_eq!(
            pc.store.get("ha"),
            Some(json!({"address": "https://example.com:8443", "on": true}))
        );
        assert_eq!(pc.keyfile.kept(), Some(secret().as_bytes()));
        // The person sees that another address counts now.
        assert!(console
            .said()
            .contains(&"Sending a test message to https://example.com:8443"));
    }

    #[test]
    fn a_webhook_address_as_the_address() {
        // It is refused there, and the refusal does not repeat it.
        let mut pc = Pc::new();
        let whole = format!("{USUAL}/api/webhook/{}", secret());
        let (outcome, _) = pc.setup(&[&whole]);
        assert_eq!(outcome, SetupOutcome::Ended);
        assert!(pc.nothing_kept());
    }

    #[test]
    fn a_refused_key_is_asked_for_three_times() {
        let mut pc = Pc::new();
        // The last is a webhook address that would send the key unencrypted.
        let open = format!("http://example.com/api/webhook/{}", secret());
        let (outcome, console) = pc.setup(&["", "", "too short", &open, &secret()]);
        assert_eq!(outcome, SetupOutcome::BadKey);
        assert_eq!(console.asked()[1..], [KEY_QUESTION; 3]);
        assert!(console.said()[2].contains("16 to 128 letters"));
        assert_eq!(console.said().last(), Some(&"Nothing was saved."));
        assert!(pc.addresses().is_empty() && pc.nothing_kept());

        pc.web.answer(200, TAKEN);
        let (outcome, _) = pc.setup(&["", "too short", &secret()]);
        assert_eq!(outcome, SetupOutcome::Connected);
    }

    #[test]
    fn input_that_ends_sets_nothing_up() {
        for typed in [&[][..], &[""], &["nas"], &["", "too short"]] {
            let mut pc = Pc::new();
            let (outcome, console) = pc.setup(typed);
            assert_eq!(outcome, SetupOutcome::Ended, "{typed:?}");
            assert_eq!(console.said().last(), Some(&"Nothing was saved."));
            assert!(pc.addresses().is_empty() && pc.nothing_kept());
        }
    }

    /// What can come of a test message other than that it is taken, with the line for it.
    #[allow(clippy::type_complexity)]
    fn results() -> Vec<(
        Result<(u16, &'static str), WebFailure>,
        Verdict,
        &'static str,
    )> {
        let refused = |reason: &str| Verdict::Refused(reason.to_string());
        let nothing = Verdict::Fault;
        vec![
            (
                Ok((200, "")),
                Verdict::SomethingElseAnswered,
                SOMETHING_ELSE,
            ),
            (
                Ok((400, r#"{"ok": false, "error": "no format"}"#)),
                refused("no format"),
                "Home Assistant refused the test message. Its reason: no format",
            ),
            (
                Ok((400, "")),
                refused(""),
                "Home Assistant refused the test message and gave no reason.",
            ),
            (
                Ok((502, "")),
                Verdict::Fault,
                "There is a fault in Home Assistant or in front of it. Is it still starting? \
                 Try again in a minute.",
            ),
            (
                Ok((404, "")),
                Verdict::Other(404),
                "The answer was status 404, which the integration never gives. Is the address \
                 right?",
            ),
            (
                Err(WebFailure::NoConnection),
                nothing.clone(),
                "Home Assistant could not be reached: no connection could be made. Is the \
                 address right, and is Home Assistant running?",
            ),
            (
                Err(WebFailure::TimedOut),
                nothing.clone(),
                "Home Assistant could not be reached: the time limit passed. Is the address \
                 right, and is Home Assistant running?",
            ),
            (Err(WebFailure::TooLarge), nothing.clone(), SOMETHING_ELSE),
            (
                Err(WebFailure::Other),
                nothing,
                "Home Assistant could not be reached: the request failed. Is the address \
                 right, and is Home Assistant running?",
            ),
        ]
    }

    fn script(web: &FakeWeb, answer: Result<(u16, &'static str), WebFailure>) {
        match answer {
            Ok((status, body)) => web.answer(status, body.as_bytes()),
            Err(failure) => web.fail(failure),
        }
    }

    #[test]
    fn setup_saves_nothing_when_the_test_fails() {
        for (answer, verdict, line) in results() {
            for (mut pc, was_set_up) in [(Pc::new(), false), (Pc::set_up(), true)] {
                script(&pc.web, answer);
                let (outcome, console) = pc.setup(&["", &secret()]);
                match answer {
                    Ok(_) => assert_eq!(outcome, SetupOutcome::NotTaken(verdict.clone())),
                    Err(failure) => assert_eq!(outcome, SetupOutcome::NoAnswer(failure)),
                }
                // Three lines on what is sent and how, and the one that the test message goes.
                assert_eq!(console.said()[4..], [line, "Nothing was saved."]);
                assert_eq!(pc.nothing_kept(), !was_set_up);
                assert_eq!(pc.as_set_up(), was_set_up);
            }
        }
    }

    #[test]
    fn a_setup_not_saved_leaves_nothing_half() {
        // What fails: the settings, or the key file.
        for settings in [true, false] {
            for (mut pc, was_set_up) in [(Pc::new(), false), (Pc::set_up(), true)] {
                pc.store.fail_writes(settings);
                pc.keyfile.fail_writes(!settings);
                pc.web.answer(200, TAKEN);
                let (outcome, console) = pc.setup(&["", &secret()]);
                assert_eq!(outcome, SetupOutcome::NotSaved(StoreError::CouldNotWrite));
                assert_eq!(
                    console.said().last(),
                    Some(&"The connection works, but it could not be saved. Nothing was saved.")
                );
                assert_eq!(pc.nothing_kept(), !was_set_up);
                assert_eq!(pc.as_set_up(), was_set_up);
            }
        }
    }

    /// A key file that can save this many times, and cannot remove when `stuck`.
    struct Worn {
        file: FakeKeyFile,
        saves: usize,
        stuck: bool,
    }

    impl KeyFile for Worn {
        fn load(&self) -> Result<Option<Vec<u8>>, StoreError> {
            self.file.load()
        }

        fn save(&mut self, secret: &[u8]) -> Result<(), StoreError> {
            self.saves = self.saves.checked_sub(1).ok_or(StoreError::CouldNotWrite)?;
            self.file.save(secret)
        }

        fn remove(&mut self) -> Result<(), StoreError> {
            match self.stuck {
                true => Err(StoreError::CouldNotWrite),
                false => self.file.remove(),
            }
        }
    }

    #[test]
    fn a_key_file_that_cannot_be_put_back() {
        for (stuck, end) in [
            (false, NOT_SET_UP),
            (
                true,
                "The key may still be on this PC: run ccomem ha off to remove it.",
            ),
        ] {
            let mut pc = Pc::set_up();
            pc.store.fail_writes(true);
            pc.web.answer(200, TAKEN);
            let mut worn = Worn {
                file: FakeKeyFile::holding(old_secret().as_bytes()),
                saves: 1,
                stuck,
            };
            let secret = secret();
            let mut console = FakeConsole::new(&["", &secret]);
            let outcome = ha_setup(&mut console, &pc.web, &mut pc.store, &mut worn);
            assert_eq!(outcome, SetupOutcome::NotSaved(StoreError::CouldNotWrite));
            pc.check(&format!("{outcome:?}"), &console);
            let said = console.said();
            assert!(said[said.len() - 1].ends_with(end), "{console:?}");
            assert_eq!(worn.file.kept().is_some(), stuck);
        }
    }

    #[test]
    fn an_unreadable_old_key_does_not_stay() {
        let mut pc = Pc::set_up();
        pc.keyfile.fail_reads(true);
        pc.web.answer(200, TAKEN);
        assert_eq!(pc.setup(&["", &secret()]).0, SetupOutcome::Connected);
        assert_eq!(pc.keyfile.kept(), Some(secret().as_bytes()));

        let mut pc = Pc::set_up();
        pc.keyfile.fail_reads(true);
        pc.store.fail_writes(true);
        pc.web.answer(200, TAKEN);
        let (outcome, _) = pc.setup(&["", &secret()]);
        assert_eq!(outcome, SetupOutcome::NotSaved(StoreError::CouldNotWrite));
        assert_eq!(pc.keyfile.kept(), None);
    }

    #[test]
    fn test_says_each_result_in_one_line() {
        let mut pc = Pc::set_up();
        pc.web.answer(200, TAKEN);
        let (outcome, said) = pc.test();
        assert_eq!(outcome, TestOutcome::Answered(Verdict::Taken));
        assert_eq!(
            said,
            ["Home Assistant took the test message. The connection works."]
        );
        assert_eq!(
            pc.addresses(),
            [format!("https://example.com/api/webhook/{}", old_secret())]
        );

        for (answer, verdict, line) in results() {
            script(&pc.web, answer);
            let (outcome, said) = pc.test();
            match answer {
                Ok(_) => assert_eq!(outcome, TestOutcome::Answered(verdict)),
                Err(failure) => assert_eq!(outcome, TestOutcome::NoAnswer(failure)),
            }
            assert_eq!(said, [line]);
        }
        assert!(pc.as_set_up());
    }

    #[test]
    fn test_with_nothing_set_up_sends_nothing() {
        let mut pc = Pc::new();
        let (outcome, said) = pc.test();
        assert_eq!(outcome, TestOutcome::NotSetUp);
        assert_eq!(said, [NOT_SET_UP]);
        assert!(pc.addresses().is_empty());
    }

    #[test]
    fn test_with_a_key_that_cannot_be_read() {
        let mut pc = Pc::set_up();
        pc.keyfile.fail_reads(true);
        let (outcome, said) = pc.test();
        assert_eq!(outcome, TestOutcome::NotRead(StoreError::CouldNotRead));
        assert_eq!(
            said,
            ["The key is on this PC, but it could not be read: run ccomem ha setup again"]
        );
        assert!(pc.addresses().is_empty());
        assert!(load(&pc.store, &pc.keyfile).is_none());
    }

    #[test]
    fn off_removes_the_address_and_the_key() {
        for mut pc in [Pc::set_up(), Pc::new()] {
            let (outcome, said) = pc.off();
            assert_eq!(outcome, OffOutcome::Off);
            assert_eq!(
                said,
                ["Home Assistant is off. The key was removed from this PC."]
            );
            assert!(pc.nothing_kept());
            assert!(load(&pc.store, &pc.keyfile).is_none());
            assert_eq!(pc.test().0, TestOutcome::NotSetUp);
        }
    }

    #[test]
    fn off_says_what_could_not_be_removed() {
        for (settings, key, start) in [
            (true, false, "Home Assistant is off and the key was removed"),
            (false, true, "Home Assistant is off, but the key could not"),
            (true, true, "Neither the key nor the address"),
        ] {
            let mut pc = Pc::set_up();
            pc.store.fail_writes(settings);
            pc.keyfile.fail_writes(key);
            let (outcome, said) = pc.off();
            assert_eq!(outcome, OffOutcome::NotRemoved(StoreError::CouldNotWrite));
            assert!(said.len() == 1 && said[0].starts_with(start), "{said:?}");
            assert_eq!(pc.store.get("ha").is_some(), settings);
            assert_eq!(pc.keyfile.kept().is_some(), key);
            // The words are true: only when both are left would anything still be sent.
            assert_eq!(load(&pc.store, &pc.keyfile).is_some(), settings && key);
        }
    }

    #[test]
    fn what_is_saved_is_read_strictly() {
        let good = json!({"address": USUAL, "on": true});
        let mut pc = Pc::set_up();
        let mut loads = |setting: &Value| {
            pc.store.set("ha", Some(setting.clone())).expect("a store");
            load(&pc.store, &pc.keyfile).is_some()
        };
        assert!(loads(&good));
        for bad in [
            json!(null),
            json!(true),
            json!([]),
            json!({}),
            json!({"address": USUAL}),
            json!({"address": USUAL, "on": false}),
            json!({"address": USUAL, "on": 1}),
            json!({"address": USUAL, "on": "true"}),
            json!({"on": true}),
            json!({"address": 5, "on": true}),
            json!({"address": "", "on": true}),
            json!({"address": "http://example.com", "on": true}),
        ] {
            assert!(!loads(&bad), "{bad}");
        }

        for bad in [
            &b""[..],
            b"short",
            b"\xff\xfe\xff\xfe\xff\xfe\xff\xfe\xff",
            &[b'a'; 129],
        ] {
            let mut pc = Pc::set_up();
            pc.keyfile = FakeKeyFile::holding(bad);
            assert!(load(&pc.store, &pc.keyfile).is_none(), "{bad:?}");
            assert_eq!(pc.test().0, TestOutcome::NotSetUp);
        }
        let mut pc = Pc::set_up();
        pc.keyfile = FakeKeyFile::new();
        assert!(load(&pc.store, &pc.keyfile).is_none());
        assert_eq!(pc.test().0, TestOutcome::NotSetUp);
    }
}
