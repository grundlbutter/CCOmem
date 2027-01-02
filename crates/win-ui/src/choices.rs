//! The page of the setup program on which a person chooses how CCOmem starts.
//!
//! Enter presses Cancel, as in the notice: nothing goes on until the person has moved to the
//! other button themselves. Closing the window by its X, by Escape or by Alt+F4 is a cancel.

#![forbid(unsafe_code)]

use crate::dialog::{show, show_through, Dialog, Ended, GO_ON};
use crate::layout::CANCEL;
use crate::{can_show_window, UiError};

/// The words of the page, and which choice is chosen at first. The words are shown as they
/// are. In the words of a button and of a choice Windows takes an `&` as the mark of a key, so
/// they have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChoicesWords<'a> {
    /// The words on the bar of the window.
    pub title: &'a str,
    /// The large line at the top.
    pub main: &'a str,
    /// The text below it. It may be empty.
    pub text: &'a str,
    /// The first choice.
    pub start_with_windows: &'a str,
    /// The second choice.
    pub start_when_asked: &'a str,
    /// Which of the two is chosen at first.
    pub chosen: Start,
    /// What the choices mean, and what a person should know before they go on. It stands below
    /// the choices, in paragraphs parted by an empty line. It may be empty.
    pub explains: &'a str,
    /// The last line of the window.
    pub foot: &'a str,
    /// The button that goes on.
    pub install: &'a str,
    /// The button that cancels.
    pub cancel: &'a str,
}

/// When CCOmem starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// With Windows.
    Windows,
    /// When the person asks for it.
    Ask,
}

/// What a person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    /// When CCOmem starts. Always [`Start::Ask`] on a page without that choice.
    pub start: Start,
}

/// The ids that Windows gives back for the two choices.
const WITH_WINDOWS: i32 = 201;
const WHEN_ASKED: i32 = 202;

/// Shows the page and waits for the person. `None` is a cancel.
///
/// With `with_service` the page has the two choices of start. Without it the page has only the
/// words and the two buttons.
///
/// An error means that no window was shown and nobody was asked.
pub fn show_choices(
    words: &ChoicesWords<'_>,
    with_service: bool,
) -> Result<Option<Choices>, UiError> {
    show_through(can_show_window(), show, &dialog(words, with_service)).map(choices)
}

/// The page as it will be shown.
fn dialog(words: &ChoicesWords<'_>, with_service: bool) -> Dialog {
    let choices = if with_service {
        vec![
            (WITH_WINDOWS, words.start_with_windows.to_string()),
            (WHEN_ASKED, words.start_when_asked.to_string()),
        ]
    } else {
        Vec::new()
    };
    Dialog {
        title: words.title.to_string(),
        main_line: words.main.to_string(),
        content: words.text.to_string(),
        choices,
        first_choice: match words.chosen {
            Start::Windows => WITH_WINDOWS,
            Start::Ask => WHEN_ASKED,
        },
        box_words: None,
        // The foot is the one place of such a window that is below the choices.
        footer: match words.explains {
            "" => words.foot.to_string(),
            explains => [explains, words.foot].join("\n\n"),
        },
        buttons: vec![
            (GO_ON, words.install.to_string()),
            (CANCEL, words.cancel.to_string()),
        ],
        default_button: CANCEL,
    }
}

/// What the person chose. Only the button that goes on goes on, and only the first choice
/// starts anything with Windows.
fn choices(ended: Ended) -> Option<Choices> {
    (ended.button == GO_ON).then_some(Choices {
        start: if ended.choice == WITH_WINDOWS {
            Start::Windows
        } else {
            Start::Ask
        },
    })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{choices, dialog, Choices, ChoicesWords, Start};
    use crate::can_show_window;
    use crate::dialog::{show_then_cancel, show_through, Dialog, Ended};

    const WORDS: ChoicesWords<'static> = ChoicesWords {
        title: "A title",
        main: "A question?",
        text: "A text.",
        start_with_windows: "With Windows",
        start_when_asked: "When asked",
        chosen: Start::Windows,
        explains: "What they mean.\n\nWhat to know.",
        foot: "A foot.",
        install: "Go on",
        cancel: "Cancel",
    };

    fn row(id: i32, words: &str) -> (i32, String) {
        (id, words.to_string())
    }

    #[test]
    fn the_page_with_the_two_choices() {
        let expected = Dialog {
            title: "A title".to_string(),
            main_line: "A question?".to_string(),
            content: "A text.".to_string(),
            choices: vec![row(201, "With Windows"), row(202, "When asked")],
            first_choice: 201,
            box_words: None,
            footer: "What they mean.\n\nWhat to know.\n\nA foot.".to_string(),
            buttons: vec![row(100, "Go on"), row(2, "Cancel")],
            default_button: 2,
        };

        assert_eq!(dialog(&WORDS, true), expected);
        // Without a service only the two choices are missing.
        let without = Dialog {
            choices: Vec::new(),
            ..expected.clone()
        };
        assert_eq!(dialog(&WORDS, false), without);
        // The other choice can be the one that is chosen at first.
        let words = ChoicesWords {
            chosen: Start::Ask,
            explains: "",
            ..WORDS
        };
        let other = Dialog {
            first_choice: 202,
            footer: "A foot.".to_string(),
            ..expected
        };
        assert_eq!(dialog(&words, true), other);
    }

    /// Cancel, the X, Escape and Alt+F4 all give the id 2. That and every other id but the
    /// one of the button that goes on is a cancel, whatever was chosen.
    #[test]
    fn only_one_button_goes_on() {
        for button in (-20..=300).chain([i32::MIN, i32::MAX]) {
            for choice in [201, 202, 0] {
                for box_ticked in [false, true] {
                    let given = choices(Ended {
                        button,
                        choice,
                        box_ticked,
                    });

                    let start = if choice == 201 {
                        Start::Windows
                    } else {
                        Start::Ask
                    };
                    let expected = Choices { start };
                    assert_eq!(given, (button == 100).then_some(expected), "{button}");
                }
            }
        }
    }

    /// The one test here that opens a window, which is why it does not run with the others.
    /// Nobody has to touch it: after 700 ms the timer of the dialog itself presses Cancel. If
    /// the window has not closed after 10 seconds, the test fails by itself.
    #[test]
    #[ignore = "it opens the window for a moment"]
    fn the_page_opens_and_cancel_closes_it() {
        let started = Instant::now();
        let (done, wait) = mpsc::channel();
        thread::spawn(move || {
            let window = |dialog: &Dialog| show_then_cancel(dialog, 700);
            let _ = done.send(show_through(
                can_show_window(),
                window,
                &dialog(&WORDS, true),
            ));
        });
        let ended = wait
            .recv_timeout(Duration::from_secs(10))
            .expect("no result within 10 seconds: is a window left open?");
        let open_for = started.elapsed();

        // The first choice was chosen, and it is a cancel.
        let expected = Ended {
            button: 2,
            choice: 201,
            box_ticked: false,
        };
        assert_eq!(ended, Ok(expected));
        assert_eq!(ended.map(choices), Ok(None));
        assert!(open_for >= Duration::from_millis(700), "{open_for:?}");
        println!("cancelled, after {} ms", open_for.as_millis());
    }
}
