//! The crate as another crate uses it: through what it makes public, and nothing else.

use ccomem_notice::{
    agreed_before, needs_notice, notice, run_notice, stored_decision, whole_text, Answer, BadSite,
    ConsoleForm, Decision, Notice, NoticeError, NoticeUi, Outcome, CONSENT_KEY, NOTICE_VERSION,
};
use ccomem_ports::testkit::{FakeClock, FakeConsole, FakeStore};
use ccomem_ports::Store;

/// A made-up time.
const NOW: u64 = 1_767_225_600;

/// A stand-in for a window that is made in another crate. It lays out every part of the
/// notice, notes how the box was set, and answers as a test tells it to.
struct Window {
    answer: Option<Answer>,
    laid_out: Vec<String>,
    box_and_again: Option<(bool, bool)>,
}

impl Window {
    fn answering(answer: Option<Answer>) -> Self {
        Window {
            answer,
            laid_out: Vec::new(),
            box_and_again: None,
        }
    }
}

impl NoticeUi for Window {
    fn show(&mut self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
        self.laid_out = [
            &notice.title,
            &notice.heading,
            &notice.reads,
            &notice.sends,
            &notice.home,
            &notice.yours,
            &notice.deleting,
            &notice.preview,
            &notice.share_title,
            &notice.share,
            &notice.later,
            &notice.agree,
            &notice.cancel,
        ]
        .map(String::clone)
        .to_vec();
        self.box_and_again = Some((share_now, again));
        self.answer
    }
}

#[test]
fn a_window_made_elsewhere_shows_it_all() {
    let mut window = Window::answering(Some(Answer {
        agreed: true,
        share: true,
    }));
    let mut store = FakeStore::new();

    let outcome = run_notice(&mut window, &mut store, &FakeClock::at(NOW), "example.com");

    assert_eq!(outcome, Ok(Outcome::Agreed { share: true }));
    assert_eq!(window.box_and_again, Some((false, false)));
    assert_eq!(window.laid_out.len(), 13);
    let whole = whole_text(&notice("example.com").expect("a good name for a site"));
    for part in &window.laid_out {
        assert!(whole.contains(part.as_str()), "{part:?}");
    }

    let kept = Decision {
        agreed: true,
        share: true,
        version: NOTICE_VERSION,
        at: NOW,
        site: Some("example.com".to_string()),
    };
    assert_eq!(store.get(CONSENT_KEY), Some(kept.to_json()));
    assert_eq!(stored_decision(&store), Some(kept));
    assert!(!needs_notice(
        stored_decision(&store).as_ref(),
        "example.com"
    ));
}

/// A window that is closed without agreeing is a cancel.
#[test]
fn a_closed_window_stores_nothing() {
    let mut window = Window::answering(Some(Answer::CANCELLED));
    let mut store = FakeStore::new();

    let outcome = run_notice(&mut window, &mut store, &FakeClock::at(NOW), "example.com");

    assert_eq!(outcome, Ok(Outcome::Cancelled));
    assert_eq!(stored_decision(&store), None);
    assert!(needs_notice(
        stored_decision(&store).as_ref(),
        "example.com"
    ));
}

/// When no window can be shown, the caller hears so and can show the console form instead.
#[test]
fn the_console_form_can_stand_in() {
    let mut window = Window::answering(None);
    let mut console = FakeConsole::new(&["", "agree"]);
    let mut store = FakeStore::new();
    let clock = FakeClock::at(NOW);

    let first = run_notice(&mut window, &mut store, &clock, "example.com");
    assert_eq!(first, Err(NoticeError::NotShown));
    assert_eq!(stored_decision(&store), None);

    let mut form = ConsoleForm::new(&mut console);
    let second = run_notice(&mut form, &mut store, &clock, "example.com");
    assert_eq!(second, Ok(Outcome::Agreed { share: false }));
    assert!(!needs_notice(
        stored_decision(&store).as_ref(),
        "example.com"
    ));
}

/// An answer belongs to the site that its notice named. Another crate sees that too: for
/// another site the same stored answer needs the notice again.
#[test]
fn an_answer_counts_for_its_own_site_only() {
    let mut window = Window::answering(Some(Answer {
        agreed: true,
        share: false,
    }));
    let mut store = FakeStore::new();

    let outcome = run_notice(&mut window, &mut store, &FakeClock::at(NOW), "Example.COM");

    assert_eq!(outcome, Ok(Outcome::Agreed { share: false }));
    let stored = stored_decision(&store).expect("the decision is stored");
    assert_eq!(stored.site.as_deref(), Some("example.com"));
    assert!(!needs_notice(Some(&stored), "example.com"));
    assert!(!needs_notice(Some(&stored), "EXAMPLE.COM"));
    assert!(needs_notice(Some(&stored), "cco.ccoverwatch.com"));

    let no_site = Decision {
        site: None,
        ..stored
    };
    assert!(needs_notice(Some(&no_site), "example.com"));
}

/// A window made elsewhere can say the same lines that the console form says first to a
/// person who agreed before.
#[test]
fn a_window_can_say_what_the_form_says() {
    let notice = notice("example.com").expect("a good name for a site");

    for share_now in [false, true] {
        let mut console = FakeConsole::new(&[]);
        let _ = ConsoleForm::new(&mut console).show(&notice, share_now, true);

        assert_eq!(console.said()[..3], agreed_before(share_now));
    }
}

#[test]
fn a_bad_site_is_refused_in_both_places() {
    let mut window = Window::answering(Some(Answer::CANCELLED));
    let mut store = FakeStore::new();

    assert_eq!(notice("example.com/<b>"), Err(BadSite));
    assert_eq!(
        run_notice(
            &mut window,
            &mut store,
            &FakeClock::at(NOW),
            "example.com/<b>"
        ),
        Err(NoticeError::BadSite)
    );
    assert_eq!(window.box_and_again, None);
}
