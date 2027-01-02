//! Showing the notice and keeping the answer.

use std::fmt;

use ccomem_ports::{Clock, Store, StoreError};

use crate::decision::{needs_notice, stored_decision, Answer, Decision, CONSENT_KEY};
use crate::words::{notice, BadSite, Notice, NOTICE_VERSION};

/// Something that can show the notice to the person and bring back their answer: a window, or
/// the form for a console.
pub trait NoticeUi {
    /// Shows the notice and waits for the answer.
    ///
    /// `share_now` says whether the optional box starts ticked. `again` says that the person
    /// agreed before and is looking at their choices again. The first time the box is never
    /// ticked for them, so `share_now` is false whenever `again` is false.
    ///
    /// Closing the notice in any way other than by agreeing is an answer that did not agree.
    /// `None` means that the notice could not be shown at all.
    fn show(&mut self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer>;
}

/// How showing the notice ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The person agreed, and the decision is stored. `share` is their choice about what
    /// their characters see of other players.
    Agreed {
        /// They chose to share it.
        share: bool,
    },
    /// The person did not agree, and no agreement of theirs stands. Nothing was stored.
    /// Nothing may be linked or sent.
    Cancelled,
    /// The person agreed before, looked at their choices again, and cancelled. What they
    /// chose before stands as it was.
    Unchanged,
}

/// Why the notice did not end in an outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeError {
    /// The name of the site is not one a notice shows.
    BadSite,
    /// The notice could not be shown at all, so the person was not asked.
    NotShown,
    /// The person agreed, but the decision could not be stored. It does not count as agreed.
    NotStored(StoreError),
}

impl fmt::Display for NoticeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoticeError::BadSite => fmt::Display::fmt(&BadSite, f),
            NoticeError::NotShown => f.write_str("the notice could not be shown"),
            NoticeError::NotStored(_) => f.write_str("the choice could not be stored"),
        }
    }
}

impl std::error::Error for NoticeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            NoticeError::NotStored(why) => Some(why),
            NoticeError::BadSite | NoticeError::NotShown => None,
        }
    }
}

impl From<BadSite> for NoticeError {
    fn from(_: BadSite) -> Self {
        NoticeError::BadSite
    }
}

/// Shows the notice for `site` and stores what the person decides.
///
/// The first time, the optional box starts empty, whatever the settings hold. The first time
/// is also every time until the person has agreed to this version of the notice for this
/// site. After that, the notice shows the choice they made last.
///
/// Agreeing stores the decision with the version of the notice, the time, and the site that
/// the notice named, in lower case. Cancelling stores nothing: without an earlier agreement
/// the outcome is [`Outcome::Cancelled`], with one it is [`Outcome::Unchanged`]. If the
/// decision cannot be stored, that is an error, and the person has not agreed.
pub fn run_notice(
    ui: &mut dyn NoticeUi,
    store: &mut dyn Store,
    clock: &dyn Clock,
    site: &str,
) -> Result<Outcome, NoticeError> {
    let notice = notice(site)?;
    // An agreement that still stands, if there is one.
    let before = stored_decision(store).filter(|decision| !needs_notice(Some(decision), site));
    let (share_now, again) = match before {
        Some(decision) => (decision.share, true),
        None => (false, false),
    };

    let answer = ui
        .show(&notice, share_now, again)
        .ok_or(NoticeError::NotShown)?;
    if !answer.agreed {
        return Ok(if again {
            Outcome::Unchanged
        } else {
            Outcome::Cancelled
        });
    }

    let decision = Decision {
        agreed: true,
        share: answer.share,
        version: NOTICE_VERSION,
        at: clock.now(),
        site: Some(site.to_ascii_lowercase()),
    };
    store
        .set(CONSENT_KEY, Some(decision.to_json()))
        .map_err(NoticeError::NotStored)?;
    Ok(Outcome::Agreed {
        share: answer.share,
    })
}

#[cfg(test)]
mod tests {
    use ccomem_ports::testkit::{FakeClock, FakeConsole, FakeStore};
    use ccomem_ports::{Store, StoreError};
    use serde_json::{json, Value};

    use super::{run_notice, NoticeError, NoticeUi, Outcome};
    use crate::arbitrary::Lines;
    use crate::console::ConsoleForm;
    use crate::decision::{Answer, CONSENT_KEY};
    use crate::words::{notice, Notice, NOTICE_VERSION};

    /// Two made-up times: when the person answered before, and now.
    const BEFORE: u64 = 1_767_225_600;
    const NOW: u64 = 1_767_312_000;

    /// How a stand-in for a window was shown.
    #[derive(Debug, PartialEq)]
    struct Shown {
        notice: Notice,
        share_now: bool,
        again: bool,
    }

    /// A stand-in for a window: it records how it was shown and gives the answer a test chose.
    struct ScriptedUi {
        answer: Option<Answer>,
        shown: Vec<Shown>,
    }

    impl ScriptedUi {
        fn answering(agreed: bool, share: bool) -> Self {
            ScriptedUi {
                answer: Some(Answer { agreed, share }),
                shown: Vec::new(),
            }
        }

        fn that_cannot_be_shown() -> Self {
            ScriptedUi {
                answer: None,
                shown: Vec::new(),
            }
        }

        /// How the box and the word "again" were set, each time it was shown.
        fn box_and_again(&self) -> Vec<(bool, bool)> {
            self.shown
                .iter()
                .map(|shown| (shown.share_now, shown.again))
                .collect()
        }
    }

    impl NoticeUi for ScriptedUi {
        fn show(&mut self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
            self.shown.push(Shown {
                notice: notice.clone(),
                share_now,
                again,
            });
            self.answer
        }
    }

    fn store_holding(value: Value) -> FakeStore {
        let mut store = FakeStore::new();
        store
            .set(CONSENT_KEY, Some(value))
            .expect("the store works");
        store
    }

    /// The site in use in these tests.
    const SITE: &str = "example.com";

    /// What the settings hold after the person agreed to this version at the time `BEFORE`.
    fn agreed_before(share: bool) -> Value {
        json!({
            "agreed": true,
            "share": share,
            "version": NOTICE_VERSION,
            "at": BEFORE,
            "site": SITE,
        })
    }

    fn agreed_now(share: bool) -> Value {
        json!({
            "agreed": true,
            "share": share,
            "version": NOTICE_VERSION,
            "at": NOW,
            "site": SITE,
        })
    }

    /// The same stored value, as the answer to a notice that named the site in use.
    fn with_site(mut stored: Value) -> Value {
        stored["site"] = json!(SITE);
        stored
    }

    fn run(ui: &mut dyn NoticeUi, store: &mut FakeStore) -> Result<Outcome, NoticeError> {
        run_notice(ui, store, &FakeClock::at(NOW), SITE)
    }

    #[test]
    fn agreeing_first_stores_the_decision() {
        let mut ui = ScriptedUi::answering(true, false);
        let mut store = FakeStore::new();

        let outcome = run(&mut ui, &mut store);

        assert_eq!(outcome, Ok(Outcome::Agreed { share: false }));
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(false)));
        assert_eq!(ui.box_and_again(), [(false, false)]);
    }

    #[test]
    fn agreeing_with_the_box_stores_it_too() {
        let mut ui = ScriptedUi::answering(true, true);
        let mut store = FakeStore::new();

        let outcome = run(&mut ui, &mut store);

        assert_eq!(outcome, Ok(Outcome::Agreed { share: true }));
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(true)));
    }

    #[test]
    fn cancelling_first_stores_nothing() {
        let mut ui = ScriptedUi::answering(false, false);
        let mut store = FakeStore::new();

        let outcome = run(&mut ui, &mut store);

        assert_eq!(outcome, Ok(Outcome::Cancelled));
        assert_eq!(store, FakeStore::new());
    }

    #[test]
    fn cancelling_with_the_box_stores_nothing() {
        let mut ui = ScriptedUi::answering(false, true);
        let mut store = FakeStore::new();

        let outcome = run(&mut ui, &mut store);

        assert_eq!(outcome, Ok(Outcome::Cancelled));
        assert_eq!(store, FakeStore::new());
    }

    #[test]
    fn the_notice_shown_names_the_site() {
        let mut ui = ScriptedUi::answering(false, false);
        let mut store = FakeStore::new();

        let outcome = run_notice(
            &mut ui,
            &mut store,
            &FakeClock::at(NOW),
            "cco.ccoverwatch.com",
        );

        assert_eq!(outcome, Ok(Outcome::Cancelled));
        assert_eq!(ui.shown.len(), 1);
        assert_eq!(
            ui.shown[0].notice,
            notice("cco.ccoverwatch.com").expect("a good name for a site")
        );
    }

    /// Whatever the settings hold, short of an agreement that stands, the box starts empty.
    #[test]
    fn the_box_is_never_on_at_a_first_show() {
        let held = [
            None,
            Some(Value::Null),
            Some(json!(true)),
            Some(json!(1)),
            Some(json!("agreed")),
            Some(json!([true, true, 1, BEFORE])),
            Some(json!({})),
            Some(json!({"share": true})),
            Some(with_site(
                json!({"agreed": false, "share": true, "version": NOTICE_VERSION, "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": true, "share": true, "version": NOTICE_VERSION - 1, "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": "true", "share": true, "version": NOTICE_VERSION, "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": 1, "share": true, "version": NOTICE_VERSION, "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": true, "share": true, "version": "1", "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": true, "share": true, "version": 1.0, "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": true, "share": true, "version": -1, "at": BEFORE}),
            )),
            Some(with_site(
                json!({"agreed": true, "share": true, "version": NOTICE_VERSION}),
            )),
            Some(with_site(
                json!({"agreed": true, "share": true, "version": NOTICE_VERSION, "at": "then"}),
            )),
            Some(json!({"consent": agreed_before(true)})),
            // An agreement for no site, for another site, and for something that is no site.
            Some(json!({"agreed": true, "share": true, "version": NOTICE_VERSION, "at": BEFORE})),
            Some(json!({
                "agreed": true,
                "share": true,
                "version": NOTICE_VERSION,
                "at": BEFORE,
                "site": "cco.ccoverwatch.com",
            })),
            Some(json!({
                "agreed": true,
                "share": true,
                "version": NOTICE_VERSION,
                "at": BEFORE,
                "site": "",
            })),
            Some(json!({
                "agreed": true,
                "share": true,
                "version": NOTICE_VERSION,
                "at": BEFORE,
                "site": [SITE],
            })),
            Some(json!({
                "agreed": true,
                "share": true,
                "version": NOTICE_VERSION,
                "at": BEFORE,
                "Site": SITE,
            })),
        ];

        for value in held {
            let mut store = FakeStore::new();
            store
                .set(CONSENT_KEY, value.clone())
                .expect("the store works");
            let mut ui = ScriptedUi::answering(false, false);

            let outcome = run(&mut ui, &mut store);

            assert_eq!(outcome, Ok(Outcome::Cancelled), "{value:?}");
            assert_eq!(ui.box_and_again(), [(false, false)], "{value:?}");
            assert_eq!(store.get(CONSENT_KEY), value, "{value:?}");
        }
    }

    /// After an agreement the notice is shown as "again", with the box as they chose it last.
    #[test]
    fn again_shows_the_last_choice() {
        for share in [false, true] {
            let mut ui = ScriptedUi::answering(false, false);
            let mut store = store_holding(agreed_before(share));

            let _ = run(&mut ui, &mut store);

            assert_eq!(ui.box_and_again(), [(share, true)]);
        }
    }

    #[test]
    fn cancelling_again_changes_nothing() {
        for share in [false, true] {
            for ticked_now in [false, true] {
                let mut ui = ScriptedUi::answering(false, ticked_now);
                let mut store = store_holding(agreed_before(share));

                let outcome = run(&mut ui, &mut store);

                assert_eq!(outcome, Ok(Outcome::Unchanged));
                assert_eq!(store, store_holding(agreed_before(share)));
            }
        }
    }

    #[test]
    fn agreeing_again_stores_choice_and_time() {
        for (before, now) in [(false, true), (true, false), (true, true), (false, false)] {
            let mut ui = ScriptedUi::answering(true, now);
            let mut store = store_holding(agreed_before(before));

            let outcome = run(&mut ui, &mut store);

            assert_eq!(outcome, Ok(Outcome::Agreed { share: now }));
            assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(now)));
        }
    }

    /// An agreement to a later version of the notice, made by a newer program, stands.
    #[test]
    fn a_later_version_counts_as_agreed() {
        let later = with_site(
            json!({"agreed": true, "share": true, "version": NOTICE_VERSION + 1, "at": BEFORE}),
        );
        let mut ui = ScriptedUi::answering(false, false);
        let mut store = store_holding(later.clone());

        let outcome = run(&mut ui, &mut store);

        assert_eq!(outcome, Ok(Outcome::Unchanged));
        assert_eq!(ui.box_and_again(), [(true, true)]);
        assert_eq!(store.get(CONSENT_KEY), Some(later));
    }

    #[test]
    fn a_failing_store_is_not_an_agreement() {
        let mut ui = ScriptedUi::answering(true, true);
        let mut store = FakeStore::new();
        store.fail_writes(true);

        let outcome = run(&mut ui, &mut store);

        assert_eq!(
            outcome,
            Err(NoticeError::NotStored(StoreError::CouldNotWrite))
        );
        assert_eq!(store.get(CONSENT_KEY), None);
    }

    #[test]
    fn a_failing_store_keeps_what_was_agreed() {
        let mut ui = ScriptedUi::answering(true, true);
        let mut store = store_holding(agreed_before(false));
        store.fail_writes(true);

        let outcome = run(&mut ui, &mut store);

        assert_eq!(
            outcome,
            Err(NoticeError::NotStored(StoreError::CouldNotWrite))
        );
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_before(false)));
    }

    #[test]
    fn a_cancel_needs_no_store() {
        let mut store = FakeStore::new();
        store.fail_writes(true);
        let mut ui = ScriptedUi::answering(false, false);
        assert_eq!(run(&mut ui, &mut store), Ok(Outcome::Cancelled));

        let mut store = store_holding(agreed_before(true));
        store.fail_writes(true);
        let mut ui = ScriptedUi::answering(false, false);
        assert_eq!(run(&mut ui, &mut store), Ok(Outcome::Unchanged));
    }

    /// An answer to an older version does not stand: the box starts empty, a cancel is a
    /// cancel, and the old answer stays as it was until they agree.
    #[test]
    fn an_older_version_is_asked_as_if_new() {
        let older = with_site(
            json!({"agreed": true, "share": true, "version": NOTICE_VERSION - 1, "at": BEFORE}),
        );

        let mut ui = ScriptedUi::answering(false, false);
        let mut store = store_holding(older.clone());
        assert_eq!(run(&mut ui, &mut store), Ok(Outcome::Cancelled));
        assert_eq!(ui.box_and_again(), [(false, false)]);
        assert_eq!(store.get(CONSENT_KEY), Some(older.clone()));

        let mut ui = ScriptedUi::answering(true, false);
        let mut store = store_holding(older);
        assert_eq!(
            run(&mut ui, &mut store),
            Ok(Outcome::Agreed { share: false })
        );
        assert_eq!(ui.box_and_again(), [(false, false)]);
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(false)));
    }

    /// The answer is stored with the site that the notice named, in lower case.
    #[test]
    fn agreeing_stores_the_site_it_showed() {
        for (site, stored) in [
            ("example.com", "example.com"),
            ("EXAMPLE.COM", "example.com"),
            ("Example.Com", "example.com"),
            ("cco.ccoverwatch.com", "cco.ccoverwatch.com"),
            ("A-1", "a-1"),
        ] {
            let mut ui = ScriptedUi::answering(true, false);
            let mut store = FakeStore::new();

            let outcome = run_notice(&mut ui, &mut store, &FakeClock::at(NOW), site);

            assert_eq!(outcome, Ok(Outcome::Agreed { share: false }), "{site:?}");
            assert_eq!(
                ui.shown[0].notice,
                notice(site).expect("a good name for a site")
            );
            assert_eq!(
                store.get(CONSENT_KEY),
                Some(json!({
                    "agreed": true,
                    "share": false,
                    "version": NOTICE_VERSION,
                    "at": NOW,
                    "site": stored,
                })),
                "{site:?}"
            );
        }
    }

    /// An agreement belongs to the one site its notice named. For another site the person is
    /// asked as if for the first time, and the old answer stays as it was until they agree.
    #[test]
    fn another_site_is_asked_as_if_new() {
        let elsewhere = json!({
            "agreed": true,
            "share": true,
            "version": NOTICE_VERSION,
            "at": BEFORE,
            "site": "cco.ccoverwatch.com",
        });

        let mut ui = ScriptedUi::answering(false, false);
        let mut store = store_holding(elsewhere.clone());
        assert_eq!(run(&mut ui, &mut store), Ok(Outcome::Cancelled));
        assert_eq!(ui.box_and_again(), [(false, false)]);
        assert_eq!(store.get(CONSENT_KEY), Some(elsewhere.clone()));

        let mut ui = ScriptedUi::answering(true, false);
        let mut store = store_holding(elsewhere.clone());
        assert_eq!(
            run(&mut ui, &mut store),
            Ok(Outcome::Agreed { share: false })
        );
        assert_eq!(ui.box_and_again(), [(false, false)]);
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(false)));

        // At the site it was given for, it stands.
        let mut ui = ScriptedUi::answering(false, false);
        let mut store = store_holding(elsewhere.clone());
        let outcome = run_notice(
            &mut ui,
            &mut store,
            &FakeClock::at(NOW),
            "cco.ccoverwatch.com",
        );
        assert_eq!(outcome, Ok(Outcome::Unchanged));
        assert_eq!(ui.box_and_again(), [(true, true)]);
        assert_eq!(store.get(CONSENT_KEY), Some(elsewhere));
    }

    /// An agreement that was stored without a site is one for no site.
    #[test]
    fn one_without_a_site_is_asked_as_if_new() {
        let no_site =
            json!({"agreed": true, "share": true, "version": NOTICE_VERSION, "at": BEFORE});

        let mut ui = ScriptedUi::answering(false, false);
        let mut store = store_holding(no_site.clone());
        assert_eq!(run(&mut ui, &mut store), Ok(Outcome::Cancelled));
        assert_eq!(ui.box_and_again(), [(false, false)]);
        assert_eq!(store.get(CONSENT_KEY), Some(no_site.clone()));

        let mut ui = ScriptedUi::answering(true, true);
        let mut store = store_holding(no_site);
        assert_eq!(
            run(&mut ui, &mut store),
            Ok(Outcome::Agreed { share: true })
        );
        assert_eq!(ui.box_and_again(), [(false, false)]);
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(true)));
    }

    /// The same site, written in another case, is the same site.
    #[test]
    fn the_same_site_in_capitals_is_again() {
        for site in ["EXAMPLE.COM", "Example.Com", "example.com"] {
            let mut ui = ScriptedUi::answering(false, false);
            let mut store = store_holding(agreed_before(true));

            let outcome = run_notice(&mut ui, &mut store, &FakeClock::at(NOW), site);

            assert_eq!(outcome, Ok(Outcome::Unchanged), "{site:?}");
            assert_eq!(ui.box_and_again(), [(true, true)], "{site:?}");
            assert_eq!(
                store.get(CONSENT_KEY),
                Some(agreed_before(true)),
                "{site:?}"
            );
        }
    }

    /// A stored value that is not a decision counts as no decision.
    #[test]
    fn a_wrong_stored_type_counts_as_none() {
        for wrong in [json!("agreed"), json!(true), json!([1, 2]), Value::Null] {
            let mut ui = ScriptedUi::answering(true, true);
            let mut store = store_holding(wrong.clone());

            let outcome = run(&mut ui, &mut store);

            assert_eq!(outcome, Ok(Outcome::Agreed { share: true }), "{wrong}");
            assert_eq!(ui.box_and_again(), [(false, false)], "{wrong}");
            assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(true)), "{wrong}");
        }
    }

    /// A notice that could not be shown is an error, and nothing is stored or changed.
    #[test]
    fn not_shown_is_an_error_storing_nothing() {
        let mut ui = ScriptedUi::that_cannot_be_shown();
        let mut store = FakeStore::new();
        assert_eq!(run(&mut ui, &mut store), Err(NoticeError::NotShown));
        assert_eq!(store, FakeStore::new());

        let mut ui = ScriptedUi::that_cannot_be_shown();
        let mut store = store_holding(agreed_before(true));
        assert_eq!(run(&mut ui, &mut store), Err(NoticeError::NotShown));
        assert_eq!(store, store_holding(agreed_before(true)));
    }

    /// A bad name for the site is an error before anything is shown or stored.
    #[test]
    fn a_bad_site_ends_before_any_show() {
        for site in ["", "example.com/<b>", "example .com", "example.com\u{7}"] {
            let mut ui = ScriptedUi::answering(true, true);
            let mut store = FakeStore::new();

            let outcome = run_notice(&mut ui, &mut store, &FakeClock::at(NOW), site);

            assert_eq!(outcome, Err(NoticeError::BadSite), "{site:?}");
            assert!(ui.shown.is_empty(), "{site:?}");
            assert_eq!(store, FakeStore::new(), "{site:?}");
        }
    }

    #[test]
    fn each_error_says_what_happened() {
        assert_eq!(
            NoticeError::BadSite.to_string(),
            "the name of the site must be 1 to 253 letters, digits, dots and dashes"
        );
        assert_eq!(
            NoticeError::NotShown.to_string(),
            "the notice could not be shown"
        );
        assert_eq!(
            NoticeError::NotStored(StoreError::CouldNotWrite).to_string(),
            "the choice could not be stored"
        );
    }

    /// An error that came from the store names the store's error as its cause. The other two
    /// have none.
    #[test]
    fn a_failed_store_is_named_as_the_cause() {
        use std::error::Error;

        let error = NoticeError::NotStored(StoreError::CouldNotWrite);

        let cause = error.source().map(|cause| cause.to_string());
        assert_eq!(cause.as_deref(), Some("it could not be written"));
        assert!(NoticeError::BadSite.source().is_none());
        assert!(NoticeError::NotShown.source().is_none());
    }

    /// The whole way at a console: a first cancel, an agreement, a look that changes nothing,
    /// and a change.
    #[test]
    fn at_a_console_from_first_time_to_change() {
        let clock = FakeClock::at(BEFORE);
        let mut store = FakeStore::new();

        // The first time: Enter at both questions. Nothing is stored.
        let mut console = FakeConsole::new(&["", ""]);
        let outcome = run_notice(
            &mut ConsoleForm::new(&mut console),
            &mut store,
            &clock,
            "example.com",
        );
        assert_eq!(outcome, Ok(Outcome::Cancelled));
        assert_eq!(store, FakeStore::new());
        assert!(!console.said().concat().contains("You agreed before."));

        // Then they share and agree.
        let mut console = FakeConsole::new(&["yes", "agree"]);
        let outcome = run_notice(
            &mut ConsoleForm::new(&mut console),
            &mut store,
            &clock,
            "example.com",
        );
        assert_eq!(outcome, Ok(Outcome::Agreed { share: true }));
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_before(true)));
        assert!(!console.said().concat().contains("You agreed before."));

        // Later they look again and cancel. Nothing changes.
        clock.set(NOW);
        let mut console = FakeConsole::new(&["", ""]);
        let outcome = run_notice(
            &mut ConsoleForm::new(&mut console),
            &mut store,
            &clock,
            "example.com",
        );
        assert_eq!(outcome, Ok(Outcome::Unchanged));
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_before(true)));
        assert_eq!(
            console.said()[0],
            "You agreed before. \"Contribute to Known Players\" is ticked."
        );

        // They look once more, and agree without sharing this time.
        let mut console = FakeConsole::new(&["", "agree"]);
        let outcome = run_notice(
            &mut ConsoleForm::new(&mut console),
            &mut store,
            &clock,
            "example.com",
        );
        assert_eq!(outcome, Ok(Outcome::Agreed { share: false }));
        assert_eq!(store.get(CONSENT_KEY), Some(agreed_now(false)));

        // And the next time the form says so.
        let mut console = FakeConsole::new(&[]);
        let outcome = run_notice(
            &mut ConsoleForm::new(&mut console),
            &mut store,
            &clock,
            "example.com",
        );
        assert_eq!(outcome, Ok(Outcome::Unchanged));
        assert_eq!(
            console.said()[0],
            "You agreed before. \"Contribute to Known Players\" is not ticked."
        );
    }

    /// 5,000 pairs of made-up lines: an agreement is stored only when the second line is the
    /// word agree.
    #[test]
    fn nothing_stored_without_the_word_agree() {
        let clock = FakeClock::at(NOW);
        let mut lines = Lines::new(1);
        let mut stored = 0;

        for _ in 0..5_000 {
            let (first, second) = (lines.line(), lines.line());
            let mut console = FakeConsole::new(&[first.as_str(), second.as_str()]);
            let mut store = FakeStore::new();

            let outcome = run_notice(
                &mut ConsoleForm::new(&mut console),
                &mut store,
                &clock,
                "example.com",
            );

            let typed_agree = second.trim().eq_ignore_ascii_case("agree");
            match outcome {
                Ok(Outcome::Agreed { .. }) => {
                    assert!(typed_agree, "{first:?} then {second:?}");
                    assert!(store.get(CONSENT_KEY).is_some());
                    stored += 1;
                }
                Ok(Outcome::Cancelled) => {
                    assert!(!typed_agree, "{first:?} then {second:?}");
                    assert_eq!(store, FakeStore::new(), "{first:?} then {second:?}");
                }
                other => panic!("{other:?} for {first:?} then {second:?}"),
            }
        }

        assert!(stored > 100, "only {stored} of the lines agreed");
    }
}
