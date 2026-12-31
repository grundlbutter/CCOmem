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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// They agreed to the notice.
    pub agreed: bool,
    /// They chose to share what their characters see of other players.
    pub share: bool,
    /// The version of the notice they answered.
    pub version: u32,
    /// When they answered, in Unix seconds.
    pub at: u64,
    /// The site that the notice named, as the notice showed it, in lower case. A notice names
    /// one site, and an answer to it counts for that site only. `None` is an answer for no
    /// site: one that was stored without a site.
    ///
    /// Read back from the settings, this is text from a file: compare it, and never show it.
    pub site: Option<String>,
}

impl Decision {
    /// The decision as the JSON value that is kept under [`CONSENT_KEY`]. The site is written
    /// only when the decision has one.
    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "agreed": self.agreed,
            "share": self.share,
            "version": self.version,
            "at": self.at,
        });
        if let (Some(site), Value::Object(parts)) = (&self.site, &mut value) {
            parts.insert("site".to_string(), Value::from(site.as_str()));
        }
        value
    }

    /// Reads a decision back. The value must be an object in which `agreed` and `share` are
    /// true or false, and `version` and `at` are whole numbers that are not negative and not
    /// too large. `site` may be missing, and that is a decision for no site; when it is there
    /// it must be a text. Other keys are ignored. Anything else is no decision at all.
    pub fn from_json(value: &Value) -> Option<Decision> {
        let parts = value.as_object()?;
        Some(Decision {
            agreed: parts.get("agreed")?.as_bool()?,
            share: parts.get("share")?.as_bool()?,
            version: u32::try_from(parts.get("version")?.as_u64()?).ok()?,
            at: parts.get("at")?.as_u64()?,
            site: match parts.get("site") {
                Some(site) => Some(site.as_str()?.to_string()),
                None => None,
            },
        })
    }

    /// Whether this is the answer to a notice that named `site`. The case of the letters a to
    /// z is ignored. A decision for no site answers for none, and an empty name is no site.
    fn names(&self, site: &str) -> bool {
        match self.site.as_deref() {
            Some(named) => !named.is_empty() && named.eq_ignore_ascii_case(site),
            None => false,
        }
    }
}

/// Whether the notice has to be shown before anything may be linked or sent: when there is no
/// decision, when the person did not agree, when they answered an older version of the
/// notice, or when the notice they answered named another site than `site`, the site in use.
pub fn needs_notice(stored: Option<&Decision>, site: &str) -> bool {
    match stored {
        Some(decision) => {
            !decision.agreed || decision.version < NOTICE_VERSION || !decision.names(site)
        }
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

    /// The site in use in these tests.
    const SITE: &str = "example.com";

    /// A decision as it was stored before answers remembered their site: one for no site.
    fn decision(agreed: bool, share: bool, version: u32) -> Decision {
        Decision {
            agreed,
            share,
            version,
            at: THEN,
            site: None,
        }
    }

    /// The same decision, as the answer to a notice that named this site.
    fn for_site(site: &str, decision: Decision) -> Decision {
        Decision {
            site: Some(site.to_string()),
            ..decision
        }
    }

    /// The same decision, as the answer to a notice that named the site in use.
    fn here(decision: Decision) -> Decision {
        for_site(SITE, decision)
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
                            site: None,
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
        assert!(needs_notice(None, SITE));
    }

    #[test]
    fn not_agreed_needs_the_notice() {
        assert!(needs_notice(
            Some(&here(decision(false, false, NOTICE_VERSION))),
            SITE
        ));
        assert!(needs_notice(
            Some(&here(decision(false, true, NOTICE_VERSION))),
            SITE
        ));
        assert!(needs_notice(
            Some(&here(decision(false, false, NOTICE_VERSION + 1))),
            SITE
        ));
    }

    #[test]
    fn an_older_version_needs_the_notice() {
        assert!(needs_notice(
            Some(&here(decision(true, false, NOTICE_VERSION - 1))),
            SITE
        ));
        assert!(needs_notice(Some(&here(decision(true, true, 0))), SITE));
    }

    /// An agreement to this version of the notice, or to a later one, stands.
    #[test]
    fn this_version_or_later_needs_no_notice() {
        assert!(!needs_notice(
            Some(&here(decision(true, false, NOTICE_VERSION))),
            SITE
        ));
        assert!(!needs_notice(
            Some(&here(decision(true, true, NOTICE_VERSION))),
            SITE
        ));
        assert!(!needs_notice(
            Some(&here(decision(true, false, NOTICE_VERSION + 1))),
            SITE
        ));
        assert!(!needs_notice(
            Some(&here(decision(true, false, u32::MAX))),
            SITE
        ));
    }

    /// A notice names one site. An agreement to it does not count for another site.
    #[test]
    fn another_site_needs_the_notice_again() {
        let agreed = here(decision(true, true, NOTICE_VERSION));
        assert!(!needs_notice(Some(&agreed), SITE));

        // Names that are nearly the one in use: a part more, a letter less, a dot more.
        let a_part_more = format!("www.{SITE}");
        let a_letter_less = SITE.trim_end_matches('m');
        let a_dot_more = format!("{SITE}.");
        let a_letter_more = format!("x{SITE}");
        for other in [
            "cco.ccoverwatch.com",
            a_part_more.as_str(),
            a_letter_less,
            a_dot_more.as_str(),
            a_letter_more.as_str(),
            "example",
            "com",
            "",
        ] {
            assert_ne!(other, SITE);
            assert!(needs_notice(Some(&agreed), other), "{other:?}");
        }

        let elsewhere = for_site("cco.ccoverwatch.com", decision(true, true, NOTICE_VERSION));
        assert!(needs_notice(Some(&elsewhere), SITE));
        assert!(!needs_notice(Some(&elsewhere), "cco.ccoverwatch.com"));
    }

    /// An answer that was stored without a site is one for no site, so it counts nowhere.
    #[test]
    fn stored_without_a_site_needs_it_again() {
        let stored = json!({"agreed": true, "share": true, "version": NOTICE_VERSION, "at": THEN});
        let read = Decision::from_json(&stored).expect("it is a decision");

        assert_eq!(read, decision(true, true, NOTICE_VERSION));
        assert_eq!(read.site, None);
        for site in [SITE, "cco.ccoverwatch.com", ""] {
            assert!(needs_notice(Some(&read), site), "{site:?}");
        }
    }

    /// The name of a site means the same in capital and in small letters.
    #[test]
    fn the_same_site_in_another_case_stands() {
        let agreed = here(decision(true, false, NOTICE_VERSION));
        for site in ["example.com", "EXAMPLE.COM", "Example.Com", "eXAMPLE.cOM"] {
            assert!(!needs_notice(Some(&agreed), site), "{site:?}");
        }

        let capitals = for_site("EXAMPLE.COM", decision(true, false, NOTICE_VERSION));
        assert!(!needs_notice(Some(&capitals), "example.com"));
        assert!(!needs_notice(Some(&capitals), "EXAMPLE.COM"));

        // Another case does not make another site the same one.
        assert!(needs_notice(Some(&agreed), "CCO.CCOVERWATCH.COM"));
        assert!(needs_notice(Some(&capitals), "cco.ccoverwatch.com"));
    }

    #[test]
    fn a_decision_for_a_site_has_five_parts() {
        assert_eq!(
            here(decision(true, false, 1)).to_json(),
            json!({"agreed": true, "share": false, "version": 1, "at": THEN, "site": SITE})
        );
        assert_eq!(
            for_site("cco.ccoverwatch.com", decision(false, true, 7)).to_json(),
            json!({
                "agreed": false,
                "share": true,
                "version": 7,
                "at": THEN,
                "site": "cco.ccoverwatch.com",
            })
        );
    }

    /// With and without a site, through JSON as a value and as text.
    #[test]
    fn a_decision_with_a_site_comes_back() {
        for site in [
            None,
            Some(SITE),
            Some("cco.ccoverwatch.com"),
            Some("a"),
            Some(""),
        ] {
            let decision = Decision {
                site: site.map(str::to_string),
                ..decision(true, true, NOTICE_VERSION)
            };

            assert_eq!(
                Decision::from_json(&decision.to_json()).as_ref(),
                Some(&decision)
            );
            let text = decision.to_json().to_string();
            let read: Value = serde_json::from_str(&text).expect("it is JSON");
            assert_eq!(Decision::from_json(&read), Some(decision));
        }
    }

    /// What is written has the parts of a decision and no others: a key that the stored value
    /// held besides them does not come along.
    #[test]
    fn the_json_keeps_unknown_keys_out() {
        let stored = json!({
            "agreed": true,
            "share": false,
            "version": NOTICE_VERSION,
            "at": THEN,
            "site": SITE,
            "note": "made up",
            "Site": "cco.ccoverwatch.com",
            "more": {"site": "cco.ccoverwatch.com"},
        });

        let read = Decision::from_json(&stored).expect("it is a decision");
        let written = read.to_json();

        assert_eq!(read, here(decision(true, false, NOTICE_VERSION)));
        let keys: Vec<&str> = written
            .as_object()
            .expect("it is an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["agreed", "at", "share", "site", "version"]);
        assert_eq!(Decision::from_json(&written), Some(read));
    }

    /// The site is a text. Anything else in its place is no decision at all, and an empty
    /// text names no site.
    #[test]
    fn a_site_of_a_wrong_type_is_no_decision() {
        let with_site = |site: Value| json!({"agreed": true, "share": true, "version": NOTICE_VERSION, "at": THEN, "site": site});

        for bad in [
            Value::Null,
            json!(true),
            json!(1),
            json!(["example.com"]),
            json!({"host": "example.com"}),
        ] {
            assert_eq!(Decision::from_json(&with_site(bad.clone())), None, "{bad}");
        }

        let empty = Decision::from_json(&with_site(json!(""))).expect("it is a decision");
        assert_eq!(empty.site.as_deref(), Some(""));
        assert!(needs_notice(Some(&empty), ""));
        assert!(needs_notice(Some(&empty), SITE));
    }

    /// The site is kept as it was stored. Only the comparison ignores the case.
    #[test]
    fn a_stored_site_is_read_as_it_is() {
        let stored =
            json!({"agreed": true, "share": true, "version": 1, "at": THEN, "site": "Example.COM"});

        let read = Decision::from_json(&stored).expect("it is a decision");

        assert_eq!(read.site.as_deref(), Some("Example.COM"));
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

        let kept = here(decision(true, false, NOTICE_VERSION));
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
