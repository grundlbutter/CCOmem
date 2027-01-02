//! Where things stand in a window, as plain data: each text, button, box and field with its
//! place, worked out by functions that call nothing. `sheet.rs` makes the controls of Windows
//! from it.

#![forbid(unsafe_code)]

use crate::face::{Face, Measure, Scale, Size};

/// A place inside a window, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

impl Place {
    /// The first row of pixels below it.
    pub(crate) fn bottom(self) -> i32 {
        self.y + self.h
    }

    /// Whether the two share a pixel.
    #[cfg(test)]
    pub(crate) fn touches(self, other: Place) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// The colour of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ink {
    /// As an ordinary text.
    Plain,
    /// A text that matters less.
    Dim,
    /// The large line of the notice.
    Blue,
    /// The sign for "all is well".
    Green,
    /// The sign for "the person is needed".
    Amber,
}

/// What a control stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ground {
    /// The page.
    Page,
    /// The edge of a window: the list of pages, and the lower part of the notice.
    Edge,
    /// A question that waits for the person.
    Question,
    /// A hint.
    Hint,
    /// A thin line between two rows.
    Line,
}

/// The kind of a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A text that breaks into lines. Without words it is a coloured piece of ground.
    Text,
    /// A button. The one that Enter presses looks like it.
    Button {
        /// Enter presses it.
        main: bool,
    },
    /// A box to tick, with words beside it.
    Tick {
        /// It is ticked.
        on: bool,
    },
    /// A field of one line to type into.
    Field {
        /// What is typed shows only as dots.
        secret: bool,
        /// It cannot be changed, only marked and copied.
        fixed: bool,
        /// The most characters that it takes.
        most: u16,
    },
    /// A long text that scrolls by itself and from which a person can copy.
    Long {
        /// Where the text after a tab begins, in pixels. 0 is a text without tabs.
        tab: i32,
    },
    /// Words that can be clicked.
    Link,
    /// Rows with a box in front of each: see [`Placed::table`].
    Table,
}

/// A row of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableRow {
    /// What tells it from the other rows.
    pub(crate) about: u64,
    /// Its box is ticked.
    pub(crate) ticked: bool,
    /// Its texts, one for each column. The box stands before the first, which is the name of the
    /// row for a screen reader.
    pub(crate) cells: Vec<String>,
}

/// What stands in a [`Kind::Table`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Table {
    /// The head of each column and its width.
    pub(crate) heads: Vec<(String, i32)>,
    pub(crate) rows: Vec<TableRow>,
    /// How high a row is.
    pub(crate) row_tall: i32,
}

/// One control and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) kind: Kind,
    /// The number of a control that a person uses, and 0 for a text.
    pub(crate) id: u16,
    pub(crate) text: String,
    pub(crate) face: Face,
    pub(crate) ink: Ink,
    pub(crate) ground: Ground,
    pub(crate) place: Place,
    /// A person can use it.
    pub(crate) enabled: bool,
    /// What the button says yes to. It takes no click and no key in the first second in which
    /// the question stands there.
    pub(crate) guards: Option<String>,
    /// The arrow keys go on to it from the control before it.
    pub(crate) follows: bool,
    /// The rows of a [`Kind::Table`].
    pub(crate) table: Option<Table>,
}

/// Distances in units, which are pixels at a scaling of 100 percent.
pub(crate) const BUTTON_SIDE: i32 = 14;
const BUTTON_ABOVE: i32 = 6;
const BUTTON_LEAST: i32 = 76;
/// From one button to the next.
pub(crate) const BUTTON_GAP: i32 = 8;
/// From the left edge of a box to its words. Windows draws the box with 13 units and a small
/// gap, so there is a little to spare.
pub(crate) const TICK_SIDE: i32 = 20;

/// Collects controls from top to bottom.
pub(crate) struct Placer<'a> {
    pub(crate) measure: Measure<'a>,
    pub(crate) scale: Scale,
    pub(crate) ground: Ground,
    pub(crate) out: Vec<Placed>,
}

impl<'a> Placer<'a> {
    pub(crate) fn new(measure: Measure<'a>, scale: Scale, ground: Ground) -> Self {
        Placer {
            measure,
            scale,
            ground,
            out: Vec::new(),
        }
    }

    /// Puts a text at `x`, `y` into lines of `w` pixels, and gives the row below it.
    pub(crate) fn text(&mut self, at: (i32, i32), w: i32, text: &str, face: Face, ink: Ink) -> i32 {
        let h = (self.measure)(text, face, w).h;
        self.put(
            Kind::Text,
            0,
            text,
            face,
            ink,
            Place {
                x: at.0,
                y: at.1,
                w,
                h,
            },
        );
        at.1 + h
    }

    /// A piece of coloured ground.
    pub(crate) fn piece(&mut self, ground: Ground, place: Place) {
        self.put(Kind::Text, 0, "", Face::Body, Ink::Plain, place);
        if let Some(last) = self.out.last_mut() {
            last.ground = ground;
        }
    }

    /// A thin line from side to side, and the row below it.
    pub(crate) fn line(&mut self, x: i32, y: i32, w: i32) -> i32 {
        let h = self.scale.px(1).max(1);
        self.piece(Ground::Line, Place { x, y, w, h });
        y + h
    }

    /// How large a button with these words is.
    pub(crate) fn button_size(&self, words: &str) -> Size {
        let text = (self.measure)(words, Face::Body, i32::MAX);
        Size {
            w: (text.w + 2 * self.scale.px(BUTTON_SIDE)).max(self.scale.with_text(BUTTON_LEAST)),
            h: text.h + 2 * self.scale.px(BUTTON_ABOVE),
        }
    }

    /// How high a box with these words is in `w` pixels.
    pub(crate) fn tick_height(&self, words: &str, w: i32) -> i32 {
        let room = (w - self.scale.with_text(TICK_SIDE)).max(1);
        let text = (self.measure)(words, Face::Body, room).h;
        text.max(self.scale.px(17))
    }

    /// Puts a control at its place.
    pub(crate) fn put(
        &mut self,
        kind: Kind,
        id: u16,
        text: &str,
        face: Face,
        ink: Ink,
        place: Place,
    ) {
        self.out.push(Placed {
            kind,
            id,
            text: text.to_string(),
            face,
            ink,
            ground: self.ground,
            place,
            enabled: true,
            guards: None,
            follows: false,
            table: None,
        });
    }
}

/// What a person does to a page that is higher than its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scroll {
    /// So many pixels down, or up when it is below zero.
    By(i32),
    /// To this row.
    To(i32),
    /// So far that this part of the page is seen.
    Show { y: i32, h: i32 },
}

/// The row of the page that stands at the top of a window of `room` pixels afterwards.
pub(crate) fn scrolled(top: i32, room: i32, tall: i32, what: Scroll) -> i32 {
    let wanted = match what {
        Scroll::By(rows) => top.saturating_add(rows),
        Scroll::To(row) => row,
        // A part that is higher than the window is shown from its beginning.
        Scroll::Show { y, h } if y < top || h >= room => y,
        Scroll::Show { y, h } if y + h > top + room => y + h - room,
        Scroll::Show { .. } => top,
    };
    wanted.clamp(0, (tall - room).max(0))
}

/// Which of the old controls each new one goes on with, so that only what changed is made
/// anew. A control that a person uses is known by its kind and its number. A text goes on with
/// the same text, and what is left over goes in order with what is left over.
pub(crate) fn kept(old: &[Placed], new: &[Placed]) -> Vec<Option<usize>> {
    let same_kind = |a: &Placed, b: &Placed| match (a.kind, b.kind) {
        (
            Kind::Field {
                secret: a,
                fixed: c,
                ..
            },
            Kind::Field {
                secret: b,
                fixed: d,
                ..
            },
        ) => (a, c) == (b, d),
        (a, b) => std::mem::discriminant(&a) == std::mem::discriminant(&b),
    };
    let mut kept = vec![None; new.len()];
    let mut taken = vec![false; old.len()];
    for (mine, one) in kept.iter_mut().zip(new) {
        if one.kind == Kind::Text {
            continue;
        }
        let found = old
            .iter()
            .zip(&taken)
            .position(|(before, taken)| !taken && before.id == one.id && same_kind(before, one));
        if let Some(taken) = found.and_then(|at| taken.get_mut(at)) {
            *taken = true;
            *mine = found;
        }
    }
    for (before, now) in stayed(&texts(old), &texts(new)) {
        if let (Some(mine), Some(taken)) = (kept.get_mut(now), taken.get_mut(before)) {
            *taken = true;
            *mine = Some(before);
        }
    }
    for (mine, one) in kept.iter_mut().zip(new) {
        if mine.is_some() || one.kind != Kind::Text {
            continue;
        }
        let found = old
            .iter()
            .zip(&taken)
            .position(|(before, taken)| !taken && before.kind == Kind::Text);
        if let Some(taken) = found.and_then(|at| taken.get_mut(at)) {
            *taken = true;
            *mine = found;
        }
    }
    kept
}

/// The texts among some controls, with their places in the list.
fn texts(all: &[Placed]) -> Vec<(usize, &Placed)> {
    all.iter()
        .enumerate()
        .filter(|(_, one)| one.kind == Kind::Text)
        .collect()
}

/// The longest row of texts that stand in both lists in the same order: for each its place in
/// the old list and in the new one.
fn stayed(old: &[(usize, &Placed)], new: &[(usize, &Placed)]) -> Vec<(usize, usize)> {
    let same = |a: &Placed, b: &Placed| a.text == b.text && a.face == b.face;
    // How many stay from one place in both lists on, worked out from the end.
    let mut longest = vec![vec![0u32; new.len() + 1]; old.len() + 1];
    let at = |longest: &[Vec<u32>], i: usize, j: usize| {
        longest
            .get(i)
            .and_then(|row| row.get(j))
            .copied()
            .unwrap_or(0)
    };
    for (i, (_, before)) in old.iter().enumerate().rev() {
        for (j, (_, now)) in new.iter().enumerate().rev() {
            let most = if same(before, now) {
                at(&longest, i + 1, j + 1) + 1
            } else {
                at(&longest, i + 1, j).max(at(&longest, i, j + 1))
            };
            if let Some(place) = longest.get_mut(i).and_then(|row| row.get_mut(j)) {
                *place = most;
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut stayed = Vec::new();
    while let (Some((before_at, before)), Some((now_at, now))) = (old.get(i), new.get(j)) {
        if same(before, now) {
            stayed.push((*before_at, *now_at));
            i += 1;
            j += 1;
        } else if at(&longest, i + 1, j) >= at(&longest, i, j + 1) {
            i += 1;
        } else {
            j += 1;
        }
    }
    stayed
}

/// Made-up letters for tests: each is as wide as its kind says, and a line breaks only between
/// words.
#[cfg(test)]
pub(crate) mod testkit {
    use super::Size;
    use crate::face::{Face, Scale};

    /// A measure of letters that are half as wide as they are high.
    pub(crate) fn measure(scale: Scale) -> impl Fn(&str, Face, i32) -> Size {
        move |text, face, width| {
            let high = match face {
                Face::Body | Face::Bold | Face::Mono | Face::Sign => 18,
                Face::Headline => 27,
                Face::Code | Face::LargeSign => 36,
            };
            let high = scale.with_text(high);
            let letter = high / 2;
            let (mut lines, mut widest) = (0, 0);
            for line in text.split('\n') {
                let mut x = 0;
                lines += 1;
                for word in line.split(' ') {
                    let w = letter * word.chars().count() as i32;
                    if x > 0 && x + letter + w > width {
                        lines += 1;
                        x = 0;
                    }
                    x += if x > 0 { letter + w } else { w };
                    // A word that is longer than a line goes on in the next ones.
                    while x > width && width >= letter {
                        lines += 1;
                        widest = width;
                        x -= width;
                    }
                    widest = widest.max(x);
                }
            }
            Size {
                w: widest,
                h: lines * high,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{kept, scrolled, Ground, Ink, Kind, Place, Placed, Scroll};
    use crate::face::Face;

    fn text(words: &str) -> Placed {
        Placed {
            kind: Kind::Text,
            id: 0,
            text: words.to_string(),
            face: Face::Body,
            ink: Ink::Plain,
            ground: Ground::Page,
            place: Place {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            enabled: true,
            guards: None,
            follows: false,
            table: None,
        }
    }

    fn used(kind: Kind, id: u16) -> Placed {
        Placed {
            kind,
            id,
            ..text("words")
        }
    }

    /// A page that is not higher than the window stands at its top whatever is done, and
    /// nobody gets past the end of a higher one.
    #[test]
    fn a_page_scrolls_between_its_ends() {
        let on = |top, what| scrolled(top, 100, 300, what);
        assert_eq!(on(0, Scroll::By(40)), 40);
        assert_eq!(on(40, Scroll::By(-90)), 0);
        assert_eq!(on(150, Scroll::By(90)), 200);
        assert_eq!(on(10, Scroll::To(i32::MAX)), 200);
        assert_eq!(on(i32::MAX, Scroll::By(i32::MAX)), 200);
        for what in [Scroll::By(40), Scroll::To(7), Scroll::Show { y: 50, h: 9 }] {
            assert_eq!(scrolled(0, 100, 100, what), 0);
            assert_eq!(scrolled(30, 100, 40, what), 0);
        }
    }

    /// What the keyboard came to is seen, and nothing moves when it is seen already.
    #[test]
    fn a_part_is_brought_into_sight() {
        let on = |top, y, h| scrolled(top, 100, 300, Scroll::Show { y, h });
        assert_eq!(on(50, 60, 20), 50);
        assert_eq!(on(50, 50, 99), 50);
        assert_eq!(on(50, 20, 20), 20);
        assert_eq!(on(50, 140, 20), 60);
        assert_eq!(on(50, 120, 150), 120);
    }

    /// A control keeps its number, so it goes on wherever it stands now.
    #[test]
    fn a_control_goes_on_by_its_number() {
        let button = Kind::Button { main: false };
        let field = |secret| Kind::Field {
            secret,
            fixed: false,
            most: 9,
        };
        let old = [used(button, 1), used(field(false), 2), used(field(true), 3)];
        let new = [
            used(field(true), 3),
            used(Kind::Button { main: true }, 1),
            used(field(true), 2),
            used(button, 4),
        ];

        // The field with the number 2 shows dots now: that is another control.
        assert_eq!(kept(&old, &new), [Some(2), Some(0), None, None]);
        // A number that stands twice by mistake does not take one control twice.
        let twice = [used(button, 1), used(button, 1)];
        assert_eq!(kept(&old, &twice), [Some(0), None]);
    }

    /// A row that comes in between leaves the texts around it alone.
    #[test]
    fn a_text_goes_on_with_the_same_text() {
        let old = [text("one"), text("two"), text("three")];

        let more = [text("one"), text("new"), text("two"), text("three")];
        assert_eq!(kept(&old, &more), [Some(0), None, Some(1), Some(2)]);
        let other = [text("one"), text("2"), text("three")];
        assert_eq!(kept(&old, &other), [Some(0), Some(1), Some(2)]);
        assert_eq!(kept(&old, &[text("three")]), [Some(2)]);
        // Two rows with the same words: a new one above them makes two new texts.
        let (a, b, c) = (text("1:00"), text("2:00"), text("sent"));
        let old = [b.clone(), c.clone(), a.clone(), c.clone()];
        let new = [text("3:00"), c.clone(), b, c.clone(), a, c];
        let two_new = [None, None, Some(0), Some(1), Some(2), Some(3)];
        assert_eq!(kept(&old, &new), two_new);
        assert_eq!(kept(&[], &old), [None; 4]);
        assert!(kept(&old, &[]).is_empty());
    }
}
