//! A small window that says something, or asks one question with two answers.
//!
//! Closing it by its X, by Escape or by Alt+F4 is the answer "no".

#![forbid(unsafe_code)]

use crate::dialog::{show, show_in_front, show_through, Dialog, Ended, GO_ON};
use crate::layout::CANCEL;
use crate::{can_show_window, UiError};

/// What the window says. The texts are shown as they are. In the words of a button and of the
/// box Windows takes an `&` as the mark of a key, so they have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message<'a> {
    /// The words on the bar of the window.
    pub title: &'a str,
    /// The large line at the top.
    pub main: &'a str,
    /// The text below it. It may be empty.
    pub text: &'a str,
    /// The button that says yes, or the only button.
    pub yes: &'a str,
    /// The button that says no, when there is one.
    pub no: Option<&'a str>,
    /// The words beside a box, when there is one. It starts empty.
    pub box_text: Option<&'a str>,
    /// The button that Enter presses. With one button, it is that one.
    pub default: DefaultButton,
}

/// Which button Enter presses, as long as the person has not moved to the other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultButton {
    /// The button that says yes.
    Yes,
    /// The button that says no.
    No,
}

/// What a person answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageAnswer {
    /// They pressed the button that says yes.
    pub yes: bool,
    /// The box was ticked when the window was closed, whatever the button was.
    pub box_ticked: bool,
}

/// Shows the message and waits until the person has closed it.
///
/// An error means that no window was shown and nobody was asked.
pub fn show_message(message: &Message<'_>) -> Result<MessageAnswer, UiError> {
    show_through(can_show_window(), show, &dialog(message)).map(answer)
}

/// The same in front of all other windows, and it stays there until it is closed: for a question
/// that another program led to, which would else open behind the window the person looks at.
pub fn show_message_in_front(message: &Message<'_>) -> Result<MessageAnswer, UiError> {
    show_through(can_show_window(), show_in_front, &dialog(message)).map(answer)
}

/// The window as it will be shown.
pub(crate) fn dialog(message: &Message<'_>) -> Dialog {
    let mut buttons = vec![(GO_ON, message.yes.to_string())];
    buttons.extend(message.no.map(|no| (CANCEL, no.to_string())));
    Dialog {
        title: message.title.to_string(),
        main_line: message.main.to_string(),
        content: message.text.to_string(),
        choices: Vec::new(),
        first_choice: 0,
        box_words: message.box_text.map(str::to_string),
        footer: String::new(),
        buttons,
        default_button: match message.default {
            DefaultButton::No if message.no.is_some() => CANCEL,
            _ => GO_ON,
        },
    }
}

/// What the person answered. Only the button that says yes says yes.
pub(crate) fn answer(ended: Ended) -> MessageAnswer {
    MessageAnswer {
        yes: ended.button == GO_ON,
        box_ticked: ended.box_ticked,
    }
}

#[cfg(test)]
mod tests {
    use super::{answer, dialog, DefaultButton, Message, MessageAnswer};
    use crate::dialog::{Dialog, Ended};

    const QUESTION: Message<'static> = Message {
        title: "A title",
        main: "A question?",
        text: "A text.",
        yes: "Do it",
        no: Some("Cancel"),
        box_text: Some("A box"),
        default: DefaultButton::No,
    };

    #[test]
    fn a_question_has_two_buttons_and_a_box() {
        let expected = Dialog {
            title: "A title".to_string(),
            main_line: "A question?".to_string(),
            content: "A text.".to_string(),
            choices: Vec::new(),
            first_choice: 0,
            box_words: Some("A box".to_string()),
            footer: String::new(),
            buttons: vec![(100, "Do it".to_string()), (2, "Cancel".to_string())],
            default_button: 2,
        };

        assert_eq!(dialog(&QUESTION), expected);
        let yes_first = Message {
            default: DefaultButton::Yes,
            ..QUESTION
        };
        assert_eq!(
            dialog(&yes_first),
            Dialog {
                default_button: 100,
                ..expected
            }
        );
    }

    /// With one button, Enter presses that one, whatever the message says.
    #[test]
    fn a_plain_message_has_one_button() {
        for default in [DefaultButton::Yes, DefaultButton::No] {
            let shown = dialog(&Message {
                no: None,
                box_text: None,
                default,
                ..QUESTION
            });

            assert_eq!(shown.buttons, [(100, "Do it".to_string())]);
            assert_eq!(shown.default_button, 100);
            assert_eq!(shown.box_words, None);
        }
    }

    /// The X, Escape and Alt+F4 give the id 2, also in a window with one button: a no.
    #[test]
    fn only_one_button_says_yes() {
        for button in (-20..=300).chain([i32::MIN, i32::MAX]) {
            for box_ticked in [false, true] {
                let given = answer(Ended {
                    button,
                    choice: 0,
                    box_ticked,
                });

                let yes = button == 100;
                assert_eq!(given, MessageAnswer { yes, box_ticked }, "{button}");
            }
        }
    }
}
