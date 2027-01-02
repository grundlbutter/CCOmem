//! Setting Home Assistant up from a window, and how it stands with it.
//! [`ha_setup`](crate::ha_setup) is the same for a console.

use ccomem_ports::{KeyFile, Store, Web};

use crate::answer::Verdict;
use crate::commands::{keep, not_taken, saved_address, try_out, SetupOutcome};
use crate::target::{parts, BadKey, HaAddress, HaKey};

/// How it stands with Home Assistant on this PC. It holds no key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HaState {
    /// It was never set up, or it was turned off.
    #[default]
    Off,
    /// Messages go to this address.
    On(HaAddress),
    /// It is set up, and the key could not be read, so nothing goes there.
    KeyNotRead,
}

/// Sends the test message to the address and with the key that a person typed, and saves both
/// only when it was taken. What was set up before stays until then. It waits for the answer,
/// 10 seconds at most.
///
/// The address may lack its `http://`, and may have a path after it. Each of the two may be a
/// whole webhook address, which holds the other one too. What a person typed is in no outcome.
pub fn connect(
    address: &str,
    key: &str,
    web: &dyn Web,
    store: &mut dyn Store,
    keyfile: &mut dyn KeyFile,
) -> SetupOutcome {
    let (address, key) = match (parts(key), parts(address)) {
        // As at the console, the address in there counts, and not the one beside it.
        (Some((address, key)), _) => (address, key),
        (None, Some((address, its_key))) if key.trim().is_empty() => (address, its_key),
        _ => (address, key),
    };
    let address = match HaAddress::from_a_field(address) {
        Ok(address) => address,
        Err(why) => return SetupOutcome::BadAddress(why),
    };
    let key = match HaKey::parse(key) {
        Ok(key) => key,
        Err(BadKey) => return SetupOutcome::BadKey,
    };
    match try_out(web, &address, &key) {
        Ok(Verdict::Taken) => match keep(&address, &key, store, keyfile) {
            Ok(()) => SetupOutcome::Connected,
            Err((error, _)) => SetupOutcome::NotSaved(error),
        },
        result => not_taken(&address, result),
    }
}

/// How it stands with Home Assistant, as far as it is kept on this PC.
pub fn state(store: &dyn Store, keyfile: &dyn KeyFile) -> HaState {
    let Some(address) = saved_address(store) else {
        return HaState::Off;
    };
    let key = keyfile.load().ok().flatten();
    let good = |key: Vec<u8>| std::str::from_utf8(&key).is_ok_and(|key| HaKey::parse(key).is_ok());
    match key.is_some_and(good) {
        true => HaState::On(address),
        false => HaState::KeyNotRead,
    }
}

#[cfg(test)]
mod tests {
    use ccomem_ports::testkit::{FakeKeyFile, FakeStore, FakeWeb};
    use ccomem_ports::{KeyFile, Store, StoreError, WebFailure};
    use serde_json::json;

    use super::{connect, state, HaState};
    use crate::{load, BadAddress, SetupOutcome, Verdict};

    const TAKEN: &[u8] = br#"{"ok": true, "integration": "cco", "format": 1}"#;
    const HOME: &str = "http://192.168.1.20:8123";

    /// A made-up key, put together when a test runs.
    fn secret() -> String {
        "Zq7-xK_2".repeat(4)
    }

    fn old_secret() -> String {
        "b5T_w9-L".repeat(3)
    }

    struct Pc {
        web: FakeWeb,
        store: FakeStore,
        keyfile: FakeKeyFile,
    }

    impl Pc {
        fn new() -> Pc {
            Pc {
                web: FakeWeb::new(),
                store: FakeStore::new(),
                keyfile: FakeKeyFile::new(),
            }
        }

        fn set_up() -> Pc {
            let mut pc = Pc::new();
            let setting = json!({"address": "http://homeassistant.local:8123", "on": true});
            pc.store.set("ha", Some(setting)).expect("a store");
            pc.keyfile = FakeKeyFile::holding(old_secret().as_bytes());
            pc
        }

        /// No outcome and no state holds a piece of what was typed.
        fn connect(&mut self, address: &str, key: &str) -> SetupOutcome {
            let came = connect(address, key, &self.web, &mut self.store, &mut self.keyfile);
            let printed = format!("{came:?} {:?} {:?}", self.state(), self.store);
            for key in [secret(), old_secret()] {
                assert!(!printed.contains(&key[..8]), "{printed}");
            }
            came
        }

        fn state(&self) -> HaState {
            state(&self.store, &self.keyfile)
        }

        fn on(&self) -> String {
            match self.state() {
                HaState::On(address) => address.to_string(),
                other => format!("{other:?}"),
            }
        }

        fn kept(&self) -> Option<Vec<u8>> {
            self.keyfile.load().expect("a key file")
        }
    }

    #[test]
    fn what_worked_is_saved() {
        let mut pc = Pc::new();
        assert_eq!(pc.state(), HaState::Off);
        pc.web.answer(200, TAKEN);
        let blanks = format!(" {}\n", secret());
        assert_eq!(pc.connect(HOME, &blanks), SetupOutcome::Connected);
        assert_eq!(pc.on(), HOME);
        assert_eq!(pc.kept(), Some(secret().into_bytes()));
        let sent = pc.web.calls();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].body, br#"{"format":1,"test":true}"#);
        // What the sender reads is the same.
        let target = load(&pc.store, &pc.keyfile).expect("it is set up");
        assert_eq!(target.expose(), sent[0].address);
    }

    /// As it is typed from a screen, or copied out of a browser.
    #[test]
    fn an_address_is_put_right() {
        for typed in [
            "192.168.1.20:8123",
            " http://192.168.1.20:8123/ ",
            "http://192.168.1.20:8123/lovelace/0?edit=1#more",
            "192.168.1.20:8123/config/integrations",
            "HTTP://192.168.1.20:8123",
        ] {
            let mut pc = Pc::new();
            pc.web.answer(200, TAKEN);
            let came = pc.connect(typed, &secret());
            assert_eq!((came, pc.on()), (SetupOutcome::Connected, HOME.to_owned()));
        }
    }

    /// The whole webhook address holds both, in whichever field it stands.
    #[test]
    fn a_whole_webhook_address_goes_into_either_field() {
        let whole = format!("{HOME}/api/webhook/{}/", secret());
        let without = whole.trim_start_matches("http://").to_owned();
        for (address, key) in [
            (whole.as_str(), ""),
            (without.as_str(), " "),
            ("", whole.as_str()),
            ("http://homeassistant.local:8123", without.as_str()),
        ] {
            let mut pc = Pc::new();
            pc.web.answer(200, TAKEN);
            assert_eq!(pc.connect(address, key), SetupOutcome::Connected);
            assert_eq!(pc.on(), HOME);
            assert_eq!(pc.kept(), Some(secret().into_bytes()));
        }
        // A key that was typed beside it counts.
        let mut pc = Pc::new();
        pc.web.answer(200, TAKEN);
        assert_eq!(pc.connect(&whole, &old_secret()), SetupOutcome::Connected);
        assert_eq!(pc.kept(), Some(old_secret().into_bytes()));
    }

    /// Nothing is sent for what cannot be right, and what was set up before stays.
    #[test]
    fn what_cannot_be_used_is_sent_nowhere() {
        for (address, why) in [
            ("", BadAddress::BadHost),
            ("ftp://192.168.1.20", BadAddress::NoScheme),
            ("http://alpha:word@192.168.1.20", BadAddress::UserPart),
            ("192.168.1.20:81234", BadAddress::BadPort),
            ("example.com", BadAddress::NeedsHttps),
            ("http://example.com/lovelace", BadAddress::NeedsHttps),
        ] {
            let mut pc = Pc::set_up();
            let came = pc.connect(address, &secret());
            assert_eq!(came, SetupOutcome::BadAddress(why), "{address}");
            assert!(pc.web.calls().is_empty());
            assert_eq!(pc.kept(), Some(old_secret().into_bytes()));
        }
        for key in [
            "",
            "word",
            "a word with blanks in it",
            "\u{e9}0123456789abcdef",
        ] {
            let mut pc = Pc::set_up();
            assert_eq!(pc.connect(HOME, key), SetupOutcome::BadKey);
            assert!(pc.web.calls().is_empty());
        }
    }

    /// A person has to do something else in each of these cases.
    #[test]
    fn each_failure_is_told_apart() {
        // Home Assistant gives the same answer to a key that it does not know, and to a message
        // that comes from outside.
        for (address, status, body, outcome) in [
            (
                HOME,
                200,
                &b""[..],
                SetupOutcome::NotTaken(Verdict::SomethingElseAnswered),
            ),
            ("https://example.com", 200, b"", SetupOutcome::FromOutside),
            (
                "https://homeassistant.local",
                200,
                b"<html>",
                SetupOutcome::NotTaken(Verdict::SomethingElseAnswered),
            ),
            (
                "https://example.com",
                500,
                b"",
                SetupOutcome::NotTaken(Verdict::Fault),
            ),
        ] {
            let mut pc = Pc::set_up();
            pc.web.answer(status, body);
            assert_eq!(pc.connect(address, &secret()), outcome, "{address}");
            assert_eq!(pc.on(), "http://homeassistant.local:8123");
            assert_eq!(pc.kept(), Some(old_secret().into_bytes()));
        }
        let mut pc = Pc::set_up();
        pc.web.fail(WebFailure::NoConnection);
        assert_eq!(
            pc.connect(HOME, &secret()),
            SetupOutcome::NoAnswer(WebFailure::NoConnection)
        );
        assert_eq!(pc.kept(), Some(old_secret().into_bytes()));
    }

    /// It worked, and the disk is full: then nothing is set up that was not before.
    #[test]
    fn what_cannot_be_saved_is_not_half_saved() {
        let mut pc = Pc::new();
        pc.web.answer(200, TAKEN);
        pc.store.fail_writes(true);
        assert_eq!(
            pc.connect(HOME, &secret()),
            SetupOutcome::NotSaved(StoreError::CouldNotWrite)
        );
        assert_eq!((pc.kept(), pc.state()), (None, HaState::Off));
    }

    #[test]
    fn a_key_that_cannot_be_read_is_said() {
        let mut pc = Pc::set_up();
        pc.keyfile = FakeKeyFile::new();
        assert_eq!(pc.state(), HaState::KeyNotRead);
        pc.keyfile = FakeKeyFile::holding(b"short");
        assert_eq!(pc.state(), HaState::KeyNotRead);
        pc.keyfile = FakeKeyFile::holding(secret().as_bytes());
        assert_eq!(pc.on(), "http://homeassistant.local:8123");
        pc.keyfile.fail_reads(true);
        assert_eq!(pc.state(), HaState::KeyNotRead);
        let off = json!({"address": HOME, "on": false});
        pc.store.set("ha", Some(off)).expect("a store");
        assert_eq!(pc.state(), HaState::Off);
    }
}
