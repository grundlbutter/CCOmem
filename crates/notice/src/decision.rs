//! What a person answered to the notice, and how the answer is kept in the settings.

use ccomem_ports::Store;
use serde_json::{json, Value};

use crate::words::NOTICE_VERSION;

/// The key of the settings under which the decision is kept.
pub const CONSENT_KEY: &str = "consent";

/// What a person answered when the notice was shown to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// They chose "I agree".
    pub agreed: bool,
    /// They chose to share what their characters see of other players. It counts only
    /// together with `agreed`.
    pub share: bool,
}

impl Answer {
    /// The answer of a person who did not agree. It shares nothing.
    pub const CANCELLED: Answer = Answer {
        agreed: false,
        share: false,
    };
}

/// A person's decision, as the settings keep it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    /// They agreed to the notice.
    pub agreed: bool,
    /// They chose to share what their characters see of other players.
    pub share: bool,
    /// The version of the notice they answered.
    pub version: u32,
    /// When they answered, in Unix seconds.
    pub at: u64,
}

impl Decision {
    /// The decision as the JSON value that is kept under [`CONSENT_KEY`].
    pub fn to_json(&self) -> Value {
        json!({
            "agreed": self.agreed,
            "share": self.share,
            "version": self.version,
            "at": self.at,
        })
    }

    /// Reads a decision back. The value must be an object in which `agreed` and `share` are
    /// true or false, and `version` and `at` are whole numbers that are not negative and not
    /// too large. Other keys are ignored. Anything else is no decision at all.
    pub fn from_json(value: &Value) -> Option<Decision> {
        let parts = value.as_object()?;
        Some(Decision {
            agreed: parts.get("agreed")?.as_bool()?,
            share: parts.get("share")?.as_bool()?,
            version: u32::try_from(parts.get("version")?.as_u64()?).ok()?,
            at: parts.get("at")?.as_u64()?,
        })
    }
}

/// Whether the notice has to be shown before anything may be linked or sent: when there is no
/// decision, when the person did not agree, or when they answered an older version of the
/// notice.
pub fn needs_notice(stored: Option<&Decision>) -> bool {
    match stored {
        Some(decision) => !decision.agreed || decision.version < NOTICE_VERSION,
        None => true,
    }
}

/// The decision the settings hold. A value that is not a decision counts as none.
///
/// What comes back can be an answer that no longer stands: ask [`needs_notice`].
pub fn stored_decision(store: &dyn Store) -> Option<Decision> {
    Decision::from_json(&store.get(CONSENT_KEY)?)
}

#[cfg(test)]
mod tests {
    use ccomem_ports::testkit::FakeStore;
    use ccomem_ports::Store;
    use serde_json::{json, Value};

    use super::{needs_notice, stored_decision, Answer, Decision, CONSENT_KEY};
    use crate::words::NOTICE_VERSION;

    /// A made-up time: the first second of 2026.
    const THEN: u64 = 1_767_225_600;

    fn decision(agreed: bool, share: bool, version: u32) -> Decision {
        Decision {
            agreed,
            share,
            version,
            at: THEN,
        }
    }

    #[test]
    fn the_key_of_the_decision_is_consent() {
        assert_eq!(CONSENT_KEY, "consent");
    }

    #[test]
    fn a_cancelled_answer_shares_nothing() {
        assert_eq!(
            Answer::CANCELLED,
            Answer {
                agreed: false,
                share: false,
            }
        );
    }

    #[test]
    fn a_decision_as_json_has_its_four_parts() {
        assert_eq!(
            decision(true, false, 1).to_json(),
            json!({"agreed": true, "share": false, "version": 1, "at": THEN})
        );
        assert_eq!(
            decision(false, true, 7).to_json(),
            json!({"agreed": false, "share": true, "version": 7, "at": THEN})
        );
    }

    #[test]
    fn a_decision_comes_back_from_json() {
        for agreed in [false, true] {
            for share in [false, true] {
                for version in [0, 1, 2, u32::MAX] {
                    for at in [0, 1, THEN, (1 << 53) - 1, u64::MAX] {
                        let decision = Decision {
                            agreed,
                            share,
                            version,
                            at,
                        };
                        assert_eq!(Decision::from_json(&decision.to_json()), Some(decision));
                    }
                }
            }
        }
    }

    /// Written out as JSON text and read again, it is the same decision.
    #[test]
    fn a_decision_survives_text_and_back() {
        let decision = decision(true, true, NOTICE_VERSION);

        let text = decision.to_json().to_string();
        let read: Value = serde_json::from_str(&text).expect("it is JSON");

        assert_eq!(Decision::from_json(&read), Some(decision));
    }

    #[test]
    fn keys_that_are_not_known_are_ignored() {
        let value = json!({
            "agreed": true,
            "share": true,
            "version": 1,
            "at": THEN,
            "note": "made up",
            "more": [1, 2, 3],
            "Agreed": false,
        });

        assert_eq!(Decision::from_json(&value), Some(decision(true, true, 1)));
    }

    #[test]
    fn only_an_object_is_a_decision() {
        let values = [
            Value::Null,
            json!(true),
            json!(1),
            json!("agreed"),
            json!([true, false, 1, THEN]),
            json!("{\"agreed\": true, \"share\": false, \"version\": 1, \"at\": 5}"),
        ];

        for value in values {
            assert_eq!(Decision::from_json(&value), None, "{value}");
        }
    }

    #[test]
    fn a_missing_part_is_no_decision() {
        let whole = json!({"agreed": true, "share": false, "version": 1, "at": THEN});
        assert!(Decision::from_json(&whole).is_some());

        for key in ["agreed", "share", "version", "at"] {
            let mut value = whole.clone();
            value.as_object_mut().expect("it is an object").remove(key);
            assert_eq!(Decision::from_json(&value), None, "without {key}");
        }
        assert_eq!(Decision::from_json(&json!({})), None);
    }

    #[test]
    fn a_wrong_type_is_no_decision() {
        let wrong = [
            ("agreed", json!("true")),
            ("agreed", json!(1)),
            ("agreed", json!(0)),
            ("agreed", Value::Null),
            ("agreed", json!([true])),
            ("share", json!("no")),
            ("share", json!(0)),
            ("share", Value::Null),
            ("share", json!({"share": true})),
            ("version", json!("1")),
            ("version", json!(1.0)),
            ("version", json!(1.5)),
            ("version", json!(-1)),
            ("version", json!(u64::from(u32::MAX) + 1)),
            ("version", json!(true)),
            ("version", Value::Null),
            ("at", json!("now")),
            ("at", json!(-5)),
            ("at", json!(1.5)),
            ("at", json!(1e18)),
            ("at", json!(false)),
            ("at", Value::Null),
        ];

        for (key, bad) in wrong {
            let mut value = json!({"agreed": true, "share": true, "version": 1, "at": THEN});
            value[key] = bad.clone();
            assert_eq!(Decision::from_json(&value), None, "{key}: {bad}");
        }
    }

    #[test]
    fn no_decision_needs_the_notice() {
        assert!(needs_notice(None));
    }

    #[test]
    fn not_agreed_needs_the_notice() {
        assert!(needs_notice(Some(&decision(false, false, NOTICE_VERSION))));
        assert!(needs_notice(Some(&decision(false, true, NOTICE_VERSION))));
        assert!(needs_notice(Some(&decision(
            false,
            false,
            NOTICE_VERSION + 1
        ))));
    }

    #[test]
    fn an_older_version_needs_the_notice() {
        assert!(needs_notice(Some(&decision(
            true,
            false,
            NOTICE_VERSION - 1
        ))));
        assert!(needs_notice(Some(&decision(true, true, 0))));
    }

    /// An agreement to this version of the notice, or to a later one, stands.
    #[test]
    fn this_version_or_later_needs_no_notice() {
        assert!(!needs_notice(Some(&decision(true, false, NOTICE_VERSION))));
        assert!(!needs_notice(Some(&decision(true, true, NOTICE_VERSION))));
        assert!(!needs_notice(Some(&decision(
            true,
            false,
            NOTICE_VERSION + 1
        ))));
        assert!(!needs_notice(Some(&decision(true, false, u32::MAX))));
    }

    #[test]
    fn the_stored_decision_is_under_consent() {
        let mut store = FakeStore::new();
        assert_eq!(stored_decision(&store), None);

        let kept = decision(true, true, NOTICE_VERSION);
        store
            .set("consent", Some(kept.to_json()))
            .expect("the store works");
        assert_eq!(stored_decision(&store), Some(kept));

        store
            .set("consent", Some(json!("agreed")))
            .expect("the store works");
        assert_eq!(stored_decision(&store), None);
    }

    #[test]
    fn another_key_is_not_the_decision() {
        let mut store = FakeStore::new();
        store
            .set(
                "Consent",
                Some(decision(true, true, NOTICE_VERSION).to_json()),
            )
            .expect("the store works");

        assert_eq!(stored_decision(&store), None);
    }
}
