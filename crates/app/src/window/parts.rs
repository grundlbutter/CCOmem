//! Short ways to say what stands on a page.

use ccomem_win_ui::{Button, Id, Look, Mark, Panel, Part, Sign};

/// A sign with its word. The word says the same as the sign, for who does not see colours.
pub fn mark(sign: Sign, word: &str) -> Mark {
    Mark {
        sign,
        word: word.to_owned(),
    }
}

/// All is well.
pub fn good() -> Mark {
    mark(Sign::Good, "Good")
}

/// It goes on by itself.
pub fn waits() -> Mark {
    mark(Sign::Waiting, "Waiting")
}

/// It goes on only when the person does something.
pub fn needs_you() -> Mark {
    mark(Sign::Trouble, "Needs you")
}

/// Something is wrong, and it is not for the person to cure.
pub fn problem() -> Mark {
    mark(Sign::Trouble, "Problem")
}

/// There is nothing yet.
pub fn not_yet() -> Mark {
    mark(Sign::Nothing, "Not yet")
}

pub fn text(look: Look, text: impl Into<String>) -> Part {
    Part::Text {
        look,
        text: text.into(),
    }
}

pub fn title(words: impl Into<String>) -> Part {
    text(Look::Large, words)
}

pub fn plain(words: impl Into<String>) -> Part {
    text(Look::Plain, words)
}

pub fn bold(words: impl Into<String>) -> Part {
    text(Look::Bold, words)
}

pub fn dim(words: impl Into<String>) -> Part {
    text(Look::Dim, words)
}

/// A row with a sign.
pub fn row(mark: Mark, text: impl Into<String>, button: Option<Button>) -> Part {
    Part::Row {
        look: match mark.sign {
            Sign::Trouble => Look::Bold,
            Sign::Nothing => Look::Dim,
            Sign::Good | Sign::Waiting => Look::Plain,
        },
        mark,
        text: text.into(),
        button,
    }
}

pub fn link(id: Id, words: &str) -> Part {
    Part::Link {
        id,
        words: words.to_owned(),
    }
}

pub fn hint(parts: Vec<Part>) -> Part {
    Part::Panel {
        panel: Panel::Hint,
        parts,
    }
}

pub fn question(parts: Vec<Part>) -> Part {
    Part::Panel {
        panel: Panel::Question,
        parts,
    }
}

/// An ordinary button of this number.
pub fn button(control: u16, words: &str) -> Button {
    Button::new(Id::new(control), words)
}

/// The button that Enter presses. A page has at most one.
pub fn main_button(control: u16, words: &str) -> Button {
    Button::default(Id::new(control), words)
}
