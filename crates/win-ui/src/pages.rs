//! A window with pages, as plain data. The program says what stands on a page, and this crate
//! draws it with Windows' own controls. Nothing here calls Windows, and nothing here is a
//! handle, so a test can hold a whole page against what it should be.
//!
//! How the two halves work together:
//!
//! - All of it happens on the one thread of the window. Nothing in [`Pages`] may wait for a
//!   file, another program or the network.
//! - The page on the screen is asked for again after each [`Event`], after [`Ui::redraw`] and
//!   [`Wake::redraw`](crate::Wake::redraw), and once a second while the window is open. Only
//!   what differs is drawn anew.
//! - Each thing that a person can use has an [`Id`]. What has the same id on the new page is the
//!   same control: it keeps the focus, and a field keeps what was typed into it.
//! - Every text is shown as it is. An `&` in it is an `&` and no mark of a key.

#![forbid(unsafe_code)]

use ccomem_notice::{Answer, Notice};

use crate::{Message, MessageAnswer, UiError};

/// The name of a control: which one it is, and what it is about.
///
/// A page that is made again gives the same thing the same id, and no two things of one page
/// have the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id {
    /// Which control of the program it is.
    pub control: u16,
    /// Whom it is about, where a page has one such control for each character: the id of the
    /// character. Else 0.
    pub about: u64,
}

impl Id {
    /// A control that the page has once.
    pub const fn new(control: u16) -> Id {
        Id { control, about: 0 }
    }

    /// A control that the page has for each character.
    pub const fn about(control: u16, about: u64) -> Id {
        Id { control, about }
    }
}

/// What the small picture of a row or of the icon says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Sign {
    /// All is well: a check mark.
    Good,
    /// There is nothing to do but to wait: three dots.
    #[default]
    Waiting,
    /// Something is in the way: an exclamation mark.
    Trouble,
    /// There is nothing to say yet: a dash.
    Nothing,
}

/// A sign and the word that says the same. There is no sign without its word, because not
/// everybody sees colours, and a screen reader reads the word.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mark {
    /// The sign.
    pub sign: Sign,
    /// Its word, such as "Good".
    pub word: String,
}

/// How a text looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Look {
    /// As the text of any window.
    #[default]
    Plain,
    /// Bold, for a title between the parts of a page.
    Bold,
    /// Grey, for what is said beside the matter.
    Dim,
    /// Large, for the headline of a page.
    Large,
    /// Very large, in letters of one width, for a code that a person compares.
    Code,
}

/// What a button does to the keys, and how careful it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ButtonKind {
    /// An ordinary button.
    #[default]
    Plain,
    /// The button that Enter presses. A page has at most one.
    Default,
    /// A button that says yes to a question. It takes no click and no key in the first second
    /// after it came onto the screen, after its words changed, and after the window came to the
    /// front. So nobody presses it who meant what stood there before. Enter reaches it only
    /// when the person has moved to it.
    Guarded,
}

/// A button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    /// Its id, which [`Event::Pressed`] gives back.
    pub id: Id,
    /// Its words. Never the name of a character.
    pub words: String,
    /// What it does to the keys.
    pub kind: ButtonKind,
    /// Whether it can be pressed. Else it is there, and grey.
    pub on: bool,
}

impl Button {
    /// An ordinary button that can be pressed.
    pub fn new(id: Id, words: &str) -> Button {
        Button {
            id,
            words: words.to_string(),
            kind: ButtonKind::Plain,
            on: true,
        }
    }

    /// The same as the button that Enter presses.
    pub fn default(id: Id, words: &str) -> Button {
        Button {
            kind: ButtonKind::Default,
            ..Button::new(id, words)
        }
    }

    /// The same as a button that says yes to a question: see [`ButtonKind::Guarded`].
    pub fn guarded(id: Id, words: &str) -> Button {
        Button {
            kind: ButtonKind::Guarded,
            ..Button::new(id, words)
        }
    }
}

/// What a field is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    /// A person types into it. The text stands in it when it first comes onto the screen;
    /// after that it holds what was typed, whatever a new page says here.
    Plain {
        /// What it starts with.
        text: String,
    },
    /// What is typed is not shown. It starts empty, and a page cannot hold a text for it. It is
    /// emptied when the person leaves the page and when the window closes.
    Secret,
    /// One line that can be marked and copied, and not changed.
    ReadOnly {
        /// The line. It changes with the page.
        text: String,
    },
}

/// A field with its name above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Its id, for [`Ui::typed`] and [`Ui::put`].
    pub id: Id,
    /// What stands above it.
    pub name: String,
    /// What it is for.
    pub kind: FieldKind,
    /// The most characters that it takes.
    pub most: u16,
    /// Whether it can be used. Else it is there, and grey.
    pub on: bool,
}

/// A row of a [`Part::List`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    /// Whom the row is about: the `about` of the [`Id`] that [`Event::Ticked`] gives back. No
    /// two rows of a list have the same.
    pub about: u64,
    /// Whether its box is ticked.
    pub ticked: bool,
    /// Its texts, one for each column. The first says whom the row is about: a screen reader
    /// calls the row by it.
    pub cells: Vec<String>,
}

/// A row of a [`Part::Log`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRow {
    /// The time, as it is to be read.
    pub time: String,
    /// What happened, as a sentence.
    pub text: String,
}

/// What the ground says on which a [`Part::Panel`] stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    /// A question that waits for the person.
    Question,
    /// A hint, which asks for nothing.
    Hint,
}

/// One part of a page. The parts stand below each other, in the order in which the page has
/// them. What does not fit is reached by scrolling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// A paragraph.
    Text {
        /// How it looks.
        look: Look,
        /// The words.
        text: String,
    },
    /// A sign, its word and a text, with at most one button at the end. The headline of a page
    /// is such a row with the look [`Look::Large`].
    Row {
        /// The sign with its word.
        mark: Mark,
        /// How the text looks.
        look: Look,
        /// The words.
        text: String,
        /// The button, when there is one.
        button: Option<Button>,
    },
    /// A box to tick. It shows what the page says: after an [`Event::Ticked`] it is the page
    /// that has to say the new state.
    Tick {
        /// Its id, which [`Event::Ticked`] gives back.
        id: Id,
        /// The words beside it. Never the name of a character.
        words: String,
        /// Whether it is ticked.
        ticked: bool,
        /// Whether it can be changed. Else it is there, and grey.
        on: bool,
    },
    /// A field.
    Field(Field),
    /// Buttons beside each other.
    Buttons(Vec<Button>),
    /// Words that can be clicked, such as the way to a page in the browser.
    Link {
        /// Its id, which [`Event::Pressed`] gives back.
        id: Id,
        /// The words.
        words: String,
    },
    /// A list with a box to tick before the first text of each row.
    List {
        /// Which control it is. Its rows are told apart by [`ListRow::about`].
        control: u16,
        /// The heads of the columns. The box of a row stands in the first.
        heads: Vec<String>,
        /// The rows, in this order.
        rows: Vec<ListRow>,
    },
    /// What happened, in rows of a time and a sentence.
    Log {
        /// Its id. It can have the focus, to be read with the keys.
        id: Id,
        /// The rows, the newest first.
        rows: Vec<LogRow>,
    },
    /// A long text of many lines in letters of one width. It can be marked and copied, and not
    /// changed.
    Sheet {
        /// Its id. It can have the focus, to be read with the keys.
        id: Id,
        /// The text. Its lines are parted by `\n`.
        text: String,
    },
    /// Parts that belong together, on a ground of their own. Buttons at its end stand beside
    /// the rest of it, when there is room. It holds no other panel.
    Panel {
        /// What it is.
        panel: Panel,
        /// Its parts.
        parts: Vec<Part>,
    },
}

impl Part {
    /// This part, or the parts of a panel.
    fn flat(&self) -> &[Part] {
        match self {
            Part::Panel { parts, .. } => parts,
            other => std::slice::from_ref(other),
        }
    }
}

/// What stands on a page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// What the answers on this page belong to, in the program's own words, such as the name of
    /// the link that it shows. It is not shown. An [`Event`] brings the mark of the page that
    /// was on the screen, and the program does nothing with an answer to an older one.
    pub mark: String,
    /// The parts, from top to bottom.
    pub parts: Vec<Part>,
}

impl Page {
    /// The parts from top to bottom, those of a panel in its place.
    pub(crate) fn flat(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().flat_map(Part::flat)
    }

    /// The ids of all that a person can use on this page, from top to bottom. No id may be in
    /// it twice.
    pub fn ids(&self) -> Vec<Id> {
        let mut ids = Vec::new();
        for part in self.flat() {
            match part {
                Part::Text { .. } | Part::Panel { .. } => {}
                Part::Row { button, .. } => ids.extend(button.iter().map(|button| button.id)),
                Part::Tick { id, .. }
                | Part::Link { id, .. }
                | Part::Log { id, .. }
                | Part::Sheet { id, .. } => ids.push(*id),
                Part::Field(field) => ids.push(field.id),
                Part::Buttons(buttons) => ids.extend(buttons.iter().map(|button| button.id)),
                Part::List { control, rows, .. } => {
                    ids.extend(rows.iter().map(|row| Id::about(*control, row.about)));
                }
            }
        }
        ids
    }
}

/// The icon beside the clock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IconState {
    /// The sign in its picture.
    pub sign: Sign,
    /// What is said when the mouse rests on it. Windows shows 127 characters. Never the name of
    /// a character.
    pub tip: String,
}

/// A row of the menu of the icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuRow {
    /// Something to choose.
    Item {
        /// Its number, from 1 on, which [`Event::Menu`] gives back.
        id: u16,
        /// The words.
        words: String,
        /// Whether it is what a double click on the icon does. Windows shows it bold.
        main: bool,
    },
    /// Grey words that only tell something.
    Words(String),
    /// A line between two parts of the menu.
    Line,
}

/// What a person did, or what came from another thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The window was opened: at the start, from the icon, or by a second start of the program.
    Opened,
    /// The window was closed by its X. It is hidden now, and the icon stays.
    Closed,
    /// The person went to this page. The page before is not on the screen any more.
    Page(usize),
    /// A button or a link was pressed.
    Pressed {
        /// The id of the button or of the link.
        id: Id,
        /// The mark of the page that it stood on.
        mark: String,
    },
    /// A box was ticked, or its tick was taken away.
    Ticked {
        /// The id of the box. For a row of a list: the control of the list, about that row.
        id: Id,
        /// Whether it is to be ticked now.
        on: bool,
        /// The mark of the page that it stood on.
        mark: String,
    },
    /// What a field holds was changed by the person. What it holds is not said here:
    /// [`Ui::typed`] gives it.
    Typed(Id),
    /// Something of the icon's menu was chosen.
    Menu(u16),
    /// The message beside the clock was clicked.
    MessageClicked,
    /// Another thread has something new: [`Wake::redraw`](crate::Wake::redraw).
    Woken,
}

/// What the window shows, and what it does.
pub trait Pages {
    /// The names of the pages, as they stand in the list on the left. Their number never
    /// changes; a name may, such as "Characters (1)".
    fn names(&self) -> Vec<String>;
    /// What stands on a page.
    fn page(&self, which: usize) -> Page;
    /// The icon beside the clock.
    fn icon(&self) -> IconState;
    /// The menu of the icon, made at the moment when it opens.
    fn menu(&self) -> Vec<MenuRow>;
    /// Does what follows from an event.
    fn heard(&mut self, event: Event, ui: &dyn Ui);
}

/// What the program can ask of the window while it does what an [`Event`] asks for.
pub trait Ui {
    /// Asks for all that is shown again.
    fn redraw(&self);
    /// Opens the window, or brings it to the front.
    fn show(&self);
    /// Goes to a page. [`Event::Page`] does not come for it.
    fn go_to(&self, page: usize);
    /// What a field of the page on the screen holds. Empty when there is no such field.
    fn typed(&self, field: Id) -> String;
    /// Puts a text into a field, in the place of what it holds. [`Event::Typed`] does not come
    /// for it.
    fn put(&self, field: Id, text: &str);
    /// Shows a message beside the clock. Windows shows none while the person plays in full
    /// screen: it comes once more as soon as Windows takes one again.
    fn message(&self, title: &str, text: &str);
    /// What the last message was about is over, so that one does not come once more.
    fn message_over(&self);
    /// Asks one question in a window of its own, and waits for the answer.
    fn ask(&self, message: &Message<'_>) -> Result<MessageAnswer, UiError>;
    /// Shows the notice and waits for the answer.
    fn notice(&self, notice: &Notice, share_now: bool, again: bool) -> Result<Answer, UiError>;
    /// Puts a text into the clipboard. Gives whether that worked. Never a key.
    fn copy(&self, text: &str) -> bool;
    /// Lets the button in the taskbar blink until the person looks.
    fn blink(&self);
    /// Takes the icon away and closes the window. [`run_pages`](crate::run_pages) gives back
    /// then.
    fn end(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_page() -> Page {
        let row = |about| ListRow {
            about,
            ticked: about == 7,
            cells: vec!["Alpha".to_string(), "130".to_string()],
        };
        Page {
            mark: "one".to_string(),
            parts: vec![
                Part::Text {
                    look: Look::Large,
                    text: "A page".to_string(),
                },
                Part::Row {
                    mark: Mark::default(),
                    look: Look::Plain,
                    text: "Something".to_string(),
                    button: Some(Button::new(Id::new(1), "See it")),
                },
                Part::Buttons(vec![
                    Button::guarded(Id::about(2, 8), "Send it"),
                    Button::default(Id::about(3, 8), "Do not send it"),
                ]),
                Part::List {
                    control: 4,
                    heads: vec!["Send this character".to_string()],
                    rows: vec![row(7), row(9)],
                },
                Part::Field(Field {
                    id: Id::new(5),
                    name: "Key".to_string(),
                    kind: FieldKind::Secret,
                    most: 200,
                    on: true,
                }),
            ],
        }
    }

    #[test]
    fn a_page_names_all_that_can_be_used() {
        let ids = [
            Id::new(1),
            Id::about(2, 8),
            Id::about(3, 8),
            Id::about(4, 7),
            Id::about(4, 9),
            Id::new(5),
        ];
        assert_eq!(a_page().ids(), ids);
    }

    /// What was on the screen is held against what should be, part by part.
    #[test]
    fn two_pages_can_be_compared() {
        let mut other = a_page();
        assert_eq!(other, a_page());
        let Some(Part::List { rows, .. }) = other.parts.get_mut(3) else {
            panic!("the list is the fourth part");
        };
        rows[1].ticked = true;
        assert_ne!(other, a_page());
    }

    #[test]
    fn the_three_kinds_of_buttons() {
        let one = Button::new(Id::new(1), "Go on");
        assert_eq!((one.kind, one.on), (ButtonKind::Plain, true));
        assert_eq!(
            Button::default(one.id, &one.words),
            Button {
                kind: ButtonKind::Default,
                ..one.clone()
            }
        );
        assert_eq!(
            Button::guarded(one.id, &one.words),
            Button {
                kind: ButtonKind::Guarded,
                ..one
            }
        );
    }
}
