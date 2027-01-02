//! The one window of CCOmem: the notice about a person's data and their choices, shown as a
//! task dialog of Windows. It says what `docs/DESIGN.md` section 6 says. The words of the
//! notice and its form for a console are in `ccomem-notice`. Only this crate calls Windows
//! for it.
//!
//! The line that stands out most is the large one at the top: the data stays the person's
//! own, and deleting it is in their hands. Below it the window says what the program reads,
//! what it sends and where, how to delete, and how to see what would be sent. The one optional
//! choice is a box, and the first time it is empty. There are two buttons and no other way to
//! answer:
//!
//! - Only the button "I agree" agrees. What is shared is the state of the box at that moment.
//! - Enter presses Cancel, because Cancel is the default button. Enter agrees only after the
//!   person has moved to the button "I agree" themselves, with the Tab key.
//! - Closing the window by its X, by Escape or by Alt+F4 is a cancel.
//! - No timer runs, so no answer is ever given for the person.
//!
//! The text is shown as it is: links are switched off. The window has no picture at all, so
//! none that suggests a warning or an error.
//!
//! # The lines a program needs
//!
//! In its `Cargo.toml`:
//!
//! ```toml
//! [dependencies]
//! ccomem-notice = { path = "../notice" }
//! ccomem-ports = { path = "../ports" }
//! ccomem-win-ui = { path = "../win-ui" }
//! ```
//!
//! And where it asks the person. [`WinNoticeUi`] gives no answer when the window cannot be
//! shown, and the form for a console takes over:
//!
//! ```no_run
//! use ccomem_notice::{run_notice, ConsoleForm, NoticeError, Outcome};
//! use ccomem_ports::{Clock, Console, Store};
//! use ccomem_win_ui::WinNoticeUi;
//!
//! fn ask(
//!     console: &mut dyn Console,
//!     store: &mut dyn Store,
//!     clock: &dyn Clock,
//!     site: &str,
//! ) -> Result<Outcome, NoticeError> {
//!     match run_notice(&mut WinNoticeUi::new(), store, clock, site) {
//!         Err(NoticeError::NotShown) => {
//!             run_notice(&mut ConsoleForm::new(console), store, clock, site)
//!         }
//!         shown => shown,
//!     }
//! }
//! ```
//!
//! That is all. For this window a program needs no manifest and no build script.
//!
//! # Why no manifest is needed
//!
//! A task dialog comes with version 6 of Windows' common controls. A program usually gets
//! that version by naming it in its manifest; without one, Windows gives it an older version,
//! which has no task dialog. This crate does not count on the program's manifest. While the
//! window is open it puts version 6 in force for its own thread, with the manifest that
//! Windows keeps in `shell32.dll` for the windows of its own shell. So the window opens the
//! same way in a program with a manifest, in one without, in a test and in an example.
//!
//! The task dialog is looked up when the window is to be shown. It is not named among the
//! things the program needs to start. So where version 6 cannot be had at all, the program
//! still starts, and [`show_notice`] returns [`UiError::NoTaskDialog`].
//!
//! A program with a manifest of its own loses nothing by this. If that manifest names
//! version 6, both ways lead to the same library.
//!
//! # A manifest still makes the text sharp
//!
//! On a screen that is set to show everything larger, Windows draws the window of a program
//! without a manifest small and then stretches it, which blurs the text. A program whose
//! manifest says that it handles the scale itself gets sharp text. The design gives the two
//! programs of this project a manifest made by `embed-manifest`. The manifest that crate
//! makes when it is asked for nothing special says so, and it names version 6 as well. It
//! takes two lines in the program's `Cargo.toml`:
//!
//! ```toml
//! [build-dependencies]
//! embed-manifest = "1"
//! ```
//!
//! and this `build.rs` beside it:
//!
//! ```text
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
//!         embed_manifest::embed_manifest(embed_manifest::new_manifest("CCOmem"))?;
//!     }
//!     println!("cargo:rerun-if-changed=build.rs");
//!     Ok(())
//! }
//! ```
//!
//! That works in the package of a program only. In a library such as this one, Cargo refuses
//! the instruction that `embed-manifest` gives, which is one more reason why this crate gets
//! version 6 by itself.

#![warn(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

pub mod choices;
mod dialog;
mod layout;
mod main_window;
pub mod message;
pub mod pages;
mod window;

use std::fmt;

use ccomem_notice::{Answer, Notice, NoticeUi};

use crate::layout::{answer, layout, Layout, Pressed};

pub use crate::choices::{show_choices, Choices, ChoicesWords, Start};
pub use crate::main_window::{bring_to_front, run_pages, Front, Wake};
pub use crate::message::{show_message, DefaultButton, Message, MessageAnswer};
pub use crate::pages::{
    Button, ButtonKind, Event, Field, FieldKind, IconState, Id, ListRow, LogRow, Look, Mark,
    MenuRow, Page, Pages, Part, Sign, Ui,
};
pub use crate::window::can_show_window;

/// Why the window was not shown. None of these is an answer: nobody was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiError {
    /// This process has no desktop that a person can see, so nobody could answer a window.
    NoDesktop,
    /// A word of the notice is longer than a line of the window, where Windows would cut it
    /// short. Only the name of a site can be that long.
    WordTooLong,
    /// Windows gave this program no task dialog: version 6 of its common controls, which
    /// brings it, could not be had.
    NoTaskDialog,
    /// Windows was asked for the window and did not show it.
    Windows {
        /// The result code that Windows gave.
        code: u32,
    },
    /// This build has no such window yet. Package A takes this away with [`run_pages`].
    NotThereYet,
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UiError::NoDesktop => f.write_str("this session has no desktop to show a window on"),
            UiError::WordTooLong => f.write_str(
                "a word of the notice, such as the name of the site, is too long for the window",
            ),
            UiError::NoTaskDialog => {
                f.write_str("Windows gave this program no task dialog to show the window with")
            }
            UiError::Windows { code } => {
                write!(f, "Windows could not show the window (code 0x{code:08X})")
            }
            UiError::NotThereYet => f.write_str("this program has no such window yet"),
        }
    }
}

impl std::error::Error for UiError {}

/// Shows the notice in a window and waits until the person has answered.
///
/// `again` says that the person agreed before and is looking at their choices again, and
/// `share_now` is the choice they made last: the box starts as they left it. The first time
/// (`again` is false) the box starts empty, whatever `share_now` says, because nothing is
/// ticked for a person.
///
/// The answer is an agreement only when the person pressed the button that agrees, and it
/// shares only if the box was ticked at that moment. Cancel, Escape, Alt+F4 and the X of the
/// window all give [`Answer::CANCELLED`]. So does Enter, as long as the person has not moved
/// to the button that agrees.
///
/// An error means that no window was shown and nobody was asked.
///
/// The call returns when the person closes the window, and not before: the window never
/// closes by itself.
pub fn show_notice(notice: &Notice, share_now: bool, again: bool) -> Result<Answer, UiError> {
    show_through(can_show_window(), window::show, notice, share_now, again)
}

/// Shows the notice through `window`, and turns what the person did there into an answer.
///
/// `desktop` says whether this process has a desktop that a person can see. Without one no
/// window is tried: it would wait for an answer that nobody can give.
fn show_through(
    desktop: bool,
    window: impl FnOnce(&Layout) -> Result<Pressed, UiError>,
    notice: &Notice,
    share_now: bool,
    again: bool,
) -> Result<Answer, UiError> {
    if !desktop {
        return Err(UiError::NoDesktop);
    }
    let layout = layout(notice, share_now, again)?;
    let pressed = window(&layout)?;
    Ok(answer(pressed))
}

/// What a [`WinNoticeUi`] shows the notice with.
type Show = fn(&Notice, bool, bool) -> Result<Answer, UiError>;

/// The notice as a window, for [`run_notice`](ccomem_notice::run_notice).
///
/// It gives `None` when the window cannot be shown: this process has no desktop that a person
/// can see ([`can_show_window`] says no), or Windows did not show the window. Nobody was
/// asked then, and the caller shows the form for a console instead.
pub struct WinNoticeUi {
    /// [`show_notice`], except in a test, which must not open a window.
    show: Show,
}

impl WinNoticeUi {
    /// The window that [`show_notice`] shows.
    pub fn new() -> Self {
        WinNoticeUi { show: show_notice }
    }
}

impl Default for WinNoticeUi {
    fn default() -> Self {
        WinNoticeUi::new()
    }
}

impl NoticeUi for WinNoticeUi {
    fn show(&mut self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
        (self.show)(notice, share_now, again).ok()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use ccomem_notice::{
        notice, run_notice, stored_decision, Answer, ConsoleForm, Notice, NoticeError, NoticeUi,
        Outcome,
    };
    use ccomem_ports::testkit::{FakeClock, FakeConsole, FakeStore};

    use super::{can_show_window, show_notice, show_through, UiError, WinNoticeUi};
    use crate::layout::{layout, Layout, Pressed, AGREE, CANCEL};
    use crate::window::show_then_cancel;

    /// A made-up time.
    const NOW: u64 = 1_767_225_600;

    /// Every way the box and the word "again" can be set.
    const BOX_AND_AGAIN: [(bool, bool); 4] =
        [(false, false), (false, true), (true, false), (true, true)];

    /// Every kind of error, with made-up codes of Windows.
    const ERRORS: [UiError; 5] = [
        UiError::NoDesktop,
        UiError::WordTooLong,
        UiError::NoTaskDialog,
        UiError::Windows { code: 0x8007_000E },
        UiError::Windows { code: 1 },
    ];

    fn for_example_com() -> Notice {
        notice("example.com").expect("a good name for a site")
    }

    /// A good name for a site that is too long for a line of the window.
    fn long_site() -> String {
        "a".repeat(253)
    }

    /// Does `work` on a thread of its own and waits for it for 10 seconds at most. A test
    /// that could be left waiting at an open window fails instead.
    fn within_10_seconds<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, wait) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(work());
        });
        wait.recv_timeout(Duration::from_secs(10))
            .expect("no result within 10 seconds: is a window left open?")
    }

    /// A stand-in for the window, in which this button is pressed.
    fn pressing(button: i32, box_ticked: bool) -> impl FnOnce(&Layout) -> Result<Pressed, UiError> {
        move |_| Ok(Pressed { button, box_ticked })
    }

    /// A stand-in for [`show_notice`](super::show_notice) that cannot show a window.
    fn no_desktop(_: &Notice, _: bool, _: bool) -> Result<Answer, UiError> {
        Err(UiError::NoDesktop)
    }

    /// A stand-in that answers with what it was told: so a test sees what reached it.
    fn echo(_: &Notice, share_now: bool, again: bool) -> Result<Answer, UiError> {
        Ok(Answer {
            agreed: again,
            share: share_now,
        })
    }

    /// A stand-in in which the person ticks the box and agrees.
    fn agrees_and_shares(_: &Notice, _: bool, _: bool) -> Result<Answer, UiError> {
        Ok(Answer {
            agreed: true,
            share: true,
        })
    }

    /// A stand-in that agrees only to a notice for the site cco.ccoverwatch.com.
    fn agrees_to_one_site(notice: &Notice, _: bool, _: bool) -> Result<Answer, UiError> {
        Ok(Answer {
            agreed: notice.sends.contains("cco.ccoverwatch.com"),
            share: false,
        })
    }

    /// Without a desktop that a person can see, no window is tried: it would wait for an
    /// answer that nobody can give.
    #[test]
    fn without_a_desktop_no_window_is_tried() {
        for (share_now, again) in BOX_AND_AGAIN {
            let mut tried = 0;
            let window = |_: &Layout| {
                tried += 1;
                Ok(Pressed {
                    button: AGREE,
                    box_ticked: true,
                })
            };

            let answer = show_through(false, window, &for_example_com(), share_now, again);

            assert_eq!(answer, Err(UiError::NoDesktop));
            assert_eq!(tried, 0);
        }
    }

    /// The window is shown with the layout of this notice, this box and this "again".
    #[test]
    fn the_window_gets_the_notice_laid_out() {
        for site in ["example.com", "cco.ccoverwatch.com"] {
            let notice = notice(site).expect("a good name for a site");
            for (share_now, again) in BOX_AND_AGAIN {
                let mut seen = Vec::new();
                let window = |layout: &Layout| {
                    seen.push(layout.clone());
                    Ok(Pressed {
                        button: CANCEL,
                        box_ticked: false,
                    })
                };

                let answer = show_through(true, window, &notice, share_now, again);

                assert_eq!(answer, Ok(Answer::CANCELLED));
                let expected = layout(&notice, share_now, again).expect("it can be shown");
                assert_eq!(seen, [expected]);
            }
        }
    }

    #[test]
    fn pressing_agree_agrees() {
        let notice = for_example_com();

        for (share_now, again) in BOX_AND_AGAIN {
            for box_ticked in [false, true] {
                let answer =
                    show_through(true, pressing(AGREE, box_ticked), &notice, share_now, again);

                let expected = Answer {
                    agreed: true,
                    share: box_ticked,
                };
                assert_eq!(answer, Ok(expected));
            }
        }
    }

    /// Cancel, the X, Escape and Alt+F4 all give the id 2. That and every other id but the
    /// one of the agree button is a cancel, which shares nothing even with the box ticked.
    #[test]
    fn anything_else_is_a_cancel() {
        let notice = for_example_com();

        for button in [CANCEL, 0, 1, 3, 6, 8, 11, 99, 101, -1, i32::MAX] {
            for box_ticked in [false, true] {
                let answer = show_through(true, pressing(button, box_ticked), &notice, true, true);

                assert_eq!(answer, Ok(Answer::CANCELLED), "{button}");
            }
        }
    }

    #[test]
    fn an_error_of_the_window_comes_through() {
        for error in ERRORS {
            let answer = show_through(true, |_| Err(error), &for_example_com(), false, false);

            assert_eq!(answer, Err(error));
        }
    }

    /// A notice that the window could not show whole opens no window.
    #[test]
    fn a_notice_too_long_opens_no_window() {
        let notice = notice(&"a".repeat(253)).expect("a good name for a site");
        let mut tried = 0;
        let window = |_: &Layout| {
            tried += 1;
            Ok(Pressed {
                button: AGREE,
                box_ticked: true,
            })
        };

        let answer = show_through(true, window, &notice, false, false);

        assert_eq!(answer, Err(UiError::WordTooLong));
        assert_eq!(tried, 0);
    }

    #[test]
    fn each_error_says_what_happened() {
        assert_eq!(
            UiError::NoDesktop.to_string(),
            "this session has no desktop to show a window on"
        );
        assert_eq!(
            UiError::WordTooLong.to_string(),
            "a word of the notice, such as the name of the site, is too long for the window"
        );
        assert_eq!(
            UiError::NoTaskDialog.to_string(),
            "Windows gave this program no task dialog to show the window with"
        );
        assert_eq!(
            UiError::Windows { code: 0x8007_000E }.to_string(),
            "Windows could not show the window (code 0x8007000E)"
        );
        assert_eq!(
            UiError::Windows { code: 5 }.to_string(),
            "Windows could not show the window (code 0x00000005)"
        );
    }

    /// An error is a word and at most one number. It has no room for a text of the notice.
    #[test]
    fn an_error_is_a_word_and_a_number() {
        assert!(std::mem::size_of::<UiError>() <= 8);
        assert_eq!(format!("{:?}", UiError::NoTaskDialog), "NoTaskDialog");
        assert_eq!(
            format!("{:?}", UiError::Windows { code: 7 }),
            "Windows { code: 7 }"
        );
        for error in ERRORS {
            let as_an_error: &dyn std::error::Error = &error;
            assert!(as_an_error.source().is_none());
            assert!(!error.to_string().is_empty());
            assert!(!error.to_string().contains('\n'));
        }
    }

    #[test]
    fn the_ui_gives_the_answer_of_the_window() {
        let notice = for_example_com();

        for (share_now, again) in BOX_AND_AGAIN {
            let mut ui = WinNoticeUi { show: echo };

            let answer = ui.show(&notice, share_now, again);

            let expected = Answer {
                agreed: again,
                share: share_now,
            };
            assert_eq!(answer, Some(expected), "{share_now} {again}");
        }
    }

    #[test]
    fn the_ui_shows_the_notice_it_was_given() {
        let mut ui = WinNoticeUi {
            show: agrees_to_one_site,
        };

        let other = ui.show(&for_example_com(), false, false);
        let that_one = ui.show(
            &notice("cco.ccoverwatch.com").expect("a good name for a site"),
            false,
            false,
        );

        assert_eq!(other, Some(Answer::CANCELLED));
        assert_eq!(that_one.map(|answer| answer.agreed), Some(true));
    }

    /// Whatever the reason, a window that was not shown is `None`: the person was not asked.
    #[test]
    fn the_ui_gives_none_for_every_error() {
        let failing: [super::Show; 4] = [
            |_, _, _| Err(UiError::NoDesktop),
            |_, _, _| Err(UiError::WordTooLong),
            |_, _, _| Err(UiError::NoTaskDialog),
            |_, _, _| Err(UiError::Windows { code: 0x8000_4005 }),
        ];

        for show in failing {
            let mut ui = WinNoticeUi { show };

            assert_eq!(ui.show(&for_example_com(), true, true), None);
        }
    }

    /// The real window, asked for a notice that it cannot show whole: no window opens, and
    /// what comes back is an error value. Which one depends on where the tests run.
    #[test]
    fn the_real_window_refuses_a_long_site() {
        let expected = if can_show_window() {
            UiError::WordTooLong
        } else {
            UiError::NoDesktop
        };

        for (share_now, again) in BOX_AND_AGAIN {
            let answer = within_10_seconds(move || {
                let notice = notice(&long_site()).expect("a good name for a site");
                show_notice(&notice, share_now, again)
            });

            assert_eq!(answer, Err(expected));
        }
    }

    /// The same through the real `WinNoticeUi`: it gives no answer, nothing is stored, and
    /// the form for a console asks instead and shows the name whole.
    #[test]
    fn the_real_ui_sends_it_to_the_console() {
        let (first, second, said) = within_10_seconds(|| {
            let site = long_site();
            let mut console = FakeConsole::new(&["", "agree"]);
            let mut store = FakeStore::new();
            let clock = FakeClock::at(NOW);

            let first = run_notice(&mut WinNoticeUi::new(), &mut store, &clock, &site);
            let kept = stored_decision(&store);
            let mut form = ConsoleForm::new(&mut console);
            let second = run_notice(&mut form, &mut store, &clock, &site);
            ((first, kept), second, console.said().join("\n"))
        });

        assert_eq!(first, (Err(NoticeError::NotShown), None));
        assert_eq!(second, Ok(Outcome::Agreed { share: false }));
        assert!(said.contains(&long_site()));
    }

    /// When the window cannot be shown, nothing is stored, the caller hears so, and the form
    /// for a console takes over.
    #[test]
    fn the_console_form_takes_over() {
        let mut window = WinNoticeUi { show: no_desktop };
        let mut console = FakeConsole::new(&["", "agree"]);
        let mut store = FakeStore::new();
        let clock = FakeClock::at(NOW);

        let first = run_notice(&mut window, &mut store, &clock, "example.com");
        assert_eq!(first, Err(NoticeError::NotShown));
        assert_eq!(stored_decision(&store), None);
        assert!(console.record().is_empty());

        let mut form = ConsoleForm::new(&mut console);
        let second = run_notice(&mut form, &mut store, &clock, "example.com");
        assert_eq!(second, Ok(Outcome::Agreed { share: false }));
    }

    /// An answer given in the window is the whole answer: it is stored, and no console is
    /// needed.
    #[test]
    fn an_answer_in_the_window_is_stored() {
        let mut window = WinNoticeUi {
            show: agrees_and_shares,
        };
        let mut store = FakeStore::new();

        let outcome = run_notice(&mut window, &mut store, &FakeClock::at(NOW), "example.com");

        assert_eq!(outcome, Ok(Outcome::Agreed { share: true }));
        let kept = stored_decision(&store).expect("the decision is stored");
        assert!(kept.agreed && kept.share);
        assert_eq!(kept.at, NOW);
    }

    /// The one test that opens a window, which is why it does not run with the others.
    ///
    /// It shows the notice as a person sees it who agreed before and shares, so the box starts
    /// ticked. Nobody has to touch it: after 700 ms the timer of the dialog itself presses
    /// Cancel. If the window has not closed after 10 seconds, the test fails by itself.
    #[test]
    #[ignore = "it opens the window for a moment"]
    fn the_window_opens_and_cancel_closes_it() {
        let started = Instant::now();
        let (pressed, answer) = within_10_seconds(|| {
            let mut pressed = None;
            let window = |layout: &Layout| {
                let ended = show_then_cancel(layout, 700);
                pressed = Some(ended);
                ended
            };
            let answer = show_through(can_show_window(), window, &for_example_com(), true, true);
            (pressed, answer)
        });
        let open_for = started.elapsed();

        let cancelled_with_the_box_ticked = Pressed {
            button: CANCEL,
            box_ticked: true,
        };
        assert_eq!(pressed, Some(Ok(cancelled_with_the_box_ticked)));
        assert_eq!(answer, Ok(Answer::CANCELLED));
        assert!(open_for >= Duration::from_millis(700), "{open_for:?}");
        println!("cancelled, after {} ms", open_for.as_millis());
    }
}
