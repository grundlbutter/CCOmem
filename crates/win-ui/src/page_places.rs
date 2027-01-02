//! Where the parts of a page stand in the main window.

#![forbid(unsafe_code)]

use crate::face::{Face, Measure, Scale, Size};
use crate::pages::{Button, ButtonKind, Field, FieldKind, Id, Look, Mark, Page, Panel, Part, Sign};
use crate::place::{Ground, Ink, Kind, Place, Placed, Placer, Table, TableRow};
use crate::place::{BUTTON_GAP, TICK_SIDE};

/// Distances in units.
const SIDE: i32 = 24;
const ABOVE: i32 = 18;
/// From the sign with its word to the text beside it.
const SIGN_GAP: i32 = 12;
/// The room for the sign of a row, which grows with the text.
const SIGN: i32 = 20;
/// The width of a field, when there is room for it.
const FIELD: i32 = 420;
/// The least room for the text between a sign and a button. Where there is less, the button
/// stands below the text.
const TEXT: i32 = 110;
/// The least lines that are seen of a log and of a long text.
const LEAST_LINES: i32 = 8;

/// What the layout has to know of the window.
pub(crate) struct Window<'a> {
    pub(crate) measure: Measure<'a>,
    pub(crate) scale: Scale,
    /// The room for the page, without a scroll bar.
    pub(crate) room: Size,
    /// The number of a control, which is the same for the same [`Id`] as long as the window
    /// is there.
    pub(crate) number: &'a dyn Fn(Id) -> u16,
    /// What was typed into a field that comes back onto the screen.
    pub(crate) typed: &'a dyn Fn(Id) -> Option<String>,
}

/// The controls of a page, and how high the page is.
pub(crate) fn places(page: &Page, window: &Window<'_>) -> (Vec<Placed>, i32) {
    let flow = Flow::new(page, window, 0);
    let spare = window.room.h - flow.1;
    // A log and a long text take the room that is left, so that they scroll and the page does
    // not.
    let stretches = |part: &Part| matches!(part, Part::Log { .. } | Part::Sheet { .. });
    if spare > 0 && page.parts.iter().any(stretches) {
        return Flow::new(page, window, spare);
    }
    flow
}

/// The sign that stands for a state.
pub(crate) fn sign(sign: Sign) -> (&'static str, Ink) {
    match sign {
        Sign::Good => ("\u{2713}", Ink::Green),
        Sign::Waiting => ("\u{22ef}", Ink::Blue),
        Sign::Trouble => ("!", Ink::Amber),
        Sign::Nothing => ("\u{2212}", Ink::Dim),
    }
}

/// What stands right above the next part, as far as it changes how that one stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    Nothing,
    /// The large line of the page, and what was said below it.
    Head,
    Row,
    /// A box or a field: a dim text below it belongs to it and begins so many pixels further
    /// in.
    Belongs(i32),
    Other,
}

struct Flow<'a, 'b> {
    window: &'a Window<'b>,
    placer: Placer<'b>,
    x: i32,
    w: i32,
    y: i32,
    /// The width of the column with the signs.
    signs: i32,
    /// Pixels that the first log or long text may have beyond its least height.
    spare: i32,
    /// The lowest row that the head of the page has taken, with its sign and its button.
    head_low: i32,
    /// The button of the head: how much room it takes at the right, and where it ends.
    head_button: (i32, i32),
    before: Before,
    /// What a question asks that stands here.
    question: String,
}

impl<'a, 'b> Flow<'a, 'b> {
    #[allow(clippy::new_ret_no_self)]
    fn new(page: &Page, window: &'a Window<'b>, spare: i32) -> (Vec<Placed>, i32) {
        let scale = window.scale;
        let side = scale.px(SIDE);
        let mut flow = Flow {
            window,
            placer: Placer::new(window.measure, scale, Ground::Page),
            x: side,
            w: (window.room.w - 2 * side).max(1),
            y: scale.px(ABOVE),
            signs: signs_width(page, window),
            spare,
            head_low: 0,
            head_button: (0, 0),
            before: Before::Nothing,
            question: question(&page.parts),
        };
        for part in &page.parts {
            flow.part(part);
        }
        flow.y = flow.y.max(flow.head_low);
        let end = flow.y + scale.px(SIDE / 2);
        (flow.placer.out, end)
    }

    fn px(&self, units: i32) -> i32 {
        self.window.scale.px(units)
    }

    fn measure(&self, text: &str, face: Face, w: i32) -> Size {
        (self.window.measure)(text, face, w.max(1))
    }

    /// The height of a line of text.
    fn line_tall(&self) -> i32 {
        self.measure("", Face::Body, 1).h
    }

    /// Ends the head of the page with a line, when what comes now is not part of it.
    fn end_head(&mut self) {
        if self.before == Before::Head {
            let y = self.y.max(self.head_low) + self.px(8);
            self.y = self.placer.line(self.x, y, self.w) + self.px(4);
            self.before = Before::Other;
        }
    }

    fn part(&mut self, part: &Part) {
        match part {
            Part::Text { look, text } => self.text(*look, text),
            Part::Row {
                mark,
                look: Look::Large,
                text,
                button,
            } => self.head(mark, text, button.as_ref()),
            Part::Row {
                mark,
                look,
                text,
                button,
            } => self.row(mark, *look, text, button.as_ref()),
            Part::Tick {
                id,
                words,
                ticked,
                on,
            } => self.tick(*id, words, *ticked, *on),
            Part::Field(field) => self.field(field),
            Part::Buttons(buttons) => {
                self.end_head();
                self.y += self.px(6);
                self.buttons(buttons);
                self.y += self.px(12);
                self.before = Before::Other;
            }
            Part::Link { id, words } => {
                self.end_head();
                self.link(*id, words);
                self.y += self.px(8);
                self.before = Before::Other;
            }
            Part::List {
                control,
                heads,
                rows,
            } => self.list(*control, heads, rows),
            Part::Log { id, rows } => {
                let text: Vec<String> = rows
                    .iter()
                    .map(|row| format!("{}\t{}", row.time.replace('\t', " "), row.text))
                    .collect();
                let times = rows.iter().take(50).map(|row| row.time.as_str());
                let widest = times.map(|time| self.measure(time, Face::Body, i32::MAX).w);
                let tab = widest.max().unwrap_or(0) + self.px(16);
                self.long(*id, &text.join("\n"), Face::Body, tab);
            }
            Part::Sheet { id, text } => self.long(*id, text, Face::Mono, 0),
            Part::Panel { panel, parts } => self.panel(*panel, parts),
        }
    }

    fn text(&mut self, look: Look, text: &str) {
        let (face, ink) = face_of(look);
        let belongs = match (self.before, look) {
            (Before::Head, Look::Dim | Look::Plain) => Some(self.signs),
            (Before::Belongs(by), Look::Dim) => Some(by),
            _ => None,
        };
        if let Some(by) = belongs {
            let at = (self.x + by, self.y);
            let taken = match self.head_button {
                (wide, low) if self.before == Before::Head && self.y < low => wide,
                _ => 0,
            };
            let w = (self.w - by - taken).max(1);
            self.y = self.placer.text(at, w, text, face, ink) + self.px(3);
            if self.before != Before::Head {
                self.y += self.px(5);
            }
            return;
        }
        self.end_head();
        let (above, below) = match look {
            Look::Large | Look::Plain | Look::Dim => (0, 8),
            Look::Bold => (10, 4),
            Look::Code => (2, 8),
        };
        if self.before != Before::Nothing {
            self.y += self.px(above);
        }
        let at = (self.x, self.y);
        self.y = self.placer.text(at, self.w, text, face, ink) + self.px(below);
        self.before = Before::Other;
    }

    /// The large line of a page with its sign, the word of the sign below that, and at the end
    /// a button.
    fn head(&mut self, mark: &Mark, text: &str, button: Option<&Button>) {
        let (top, x, w) = (self.y, self.x, self.w);
        let signs = self.signs;
        let (glyph, ink) = sign(mark.sign);
        let word_w = (signs - self.px(SIGN_GAP)).max(1);
        let y = self
            .placer
            .text((x, top), word_w, glyph, Face::LargeSign, ink);
        let low = match mark.word.as_str() {
            "" => y,
            word => self.placer.text((x, y), word_w, word, Face::Bold, ink),
        };
        let size = button.map(|one| self.placer.button_size(&one.words));
        let (button_w, below) = self.beside(size);
        let at = (x + signs, top + self.px(3));
        let text_w = (w - signs - button_w).max(1);
        let text_low = self
            .placer
            .text(at, text_w, text, Face::Headline, Ink::Plain);
        self.y = text_low + self.px(2);
        let mut lowest = low;
        if let (Some(button), Some(size), true) = (button, size, below) {
            let y = self.y.max(low) + self.px(4);
            self.button(button, self.below_text(size), y, size);
            self.y = y + size.h + self.px(6);
        } else if let (Some(button), Some(size)) = (button, size) {
            self.button(button, x + w - size.w, top + self.px(4), size);
            self.head_button = (button_w, top + self.px(4) + size.h);
            lowest = lowest.max(self.head_button.1);
        }
        // What is said below the line stands beside the word of the sign.
        self.before = Before::Head;
        self.head_low = lowest;
    }

    /// How much room a button takes from the text at its left, and whether there is too little
    /// for both, so that it stands below the text.
    fn beside(&self, button: Option<Size>) -> (i32, bool) {
        let wide = button.map_or(0, |size| size.w + self.px(SIGN_GAP));
        let below = wide > 0 && self.w - self.signs - wide < self.window.scale.with_text(TEXT);
        (if below { 0 } else { wide }, below)
    }

    /// Where a button begins that stands below the text of its row.
    fn below_text(&self, size: Size) -> i32 {
        self.x + self.signs.min(self.w - size.w).max(0)
    }

    fn row(&mut self, mark: &Mark, look: Look, text: &str, button: Option<&Button>) {
        self.end_head();
        if self.before == Before::Row {
            self.y = self.placer.line(self.x, self.y, self.w);
        }
        let (glyph, ink) = sign(mark.sign);
        let (face, text_ink) = face_of(look);
        let size = button.map(|one| self.placer.button_size(&one.words));
        let (button_w, below) = self.beside(size);
        let text_w = (self.w - self.signs - button_w).max(1);
        let glyph_w = self.window.scale.with_text(SIGN);
        let glyph_h = self.measure(glyph, Face::Sign, i32::MAX).h;
        let line = self.line_tall();
        let text_h = self.measure(text, face, text_w).h;
        let inner = text_h
            .max(glyph_h)
            .max(size.map_or(0, |size| if below { 0 } else { size.h }))
            .max(line + self.px(4));
        let top = self.y + self.px(if button.is_some() { 6 } else { 7 });
        // The sign stands beside the first line of a longer text.
        let first = top + (inner - text_h) / 2;
        let beside = |h: i32| first + (line - h) / 2;
        let x = self.x;
        self.placer
            .text((x, beside(glyph_h)), glyph_w, glyph, Face::Sign, ink);
        if !mark.word.is_empty() {
            let word_w = (self.signs - glyph_w - self.px(SIGN_GAP)).max(1);
            let at = (x + glyph_w, first);
            self.placer.text(at, word_w, &mark.word, Face::Body, ink);
        }
        let at = (x + self.signs, first);
        self.placer.text(at, text_w, text, face, text_ink);
        let mut low = top + inner;
        if let (Some(button), Some(size)) = (button, size) {
            let at = if below {
                low += size.h + self.px(4);
                (self.below_text(size), low - size.h)
            } else {
                (x + self.w - size.w, top + (inner - size.h) / 2)
            };
            self.button(button, at.0, at.1, size);
        }
        self.y = low + (top - self.y);
        self.before = Before::Row;
    }

    fn button(&mut self, button: &Button, x: i32, y: i32, size: Size) {
        let main = button.kind == ButtonKind::Default;
        let place = Place {
            x,
            y,
            // It never leaves the page, where nobody could find it.
            w: size.w.min(self.x + self.w - x).max(1),
            h: size.h,
        };
        let id = (self.window.number)(button.id);
        let kind = Kind::Button { main };
        self.placer
            .put(kind, id, &button.words, Face::Body, Ink::Plain, place);
        if let Some(last) = self.placer.out.last_mut() {
            last.enabled = button.on;
            last.guards = (button.kind == ButtonKind::Guarded).then(|| self.question.clone());
        }
    }

    /// Buttons beside each other, and below each other where there is no room.
    fn buttons(&mut self, buttons: &[Button]) {
        let gap = self.px(BUTTON_GAP);
        let (mut x, mut tall) = (self.x, 0);
        for (at, button) in buttons.iter().enumerate() {
            let size = self.placer.button_size(&button.words);
            if at > 0 && x + size.w > self.x + self.w {
                x = self.x;
                self.y += tall + gap;
            }
            self.button(button, x, self.y, size);
            if let Some(last) = self.placer.out.last_mut() {
                last.follows = at > 0;
            }
            x += size.w + gap;
            tall = size.h;
        }
        self.y += tall;
    }

    fn link(&mut self, id: Id, words: &str) {
        let size = self.measure(words, Face::Body, self.w);
        let place = Place {
            x: self.x,
            y: self.y,
            // The control draws a frame around its words while it has the keyboard.
            w: (size.w + self.px(4)).min(self.w),
            h: size.h,
        };
        let id = (self.window.number)(id);
        self.placer
            .put(Kind::Link, id, words, Face::Body, Ink::Plain, place);
        self.y += size.h;
    }

    fn tick(&mut self, id: Id, words: &str, ticked: bool, on: bool) {
        self.end_head();
        let h = self.placer.tick_height(words, self.w);
        let side = self.placer.scale.with_text(TICK_SIDE);
        // The box takes clicks beside its words, but not in the empty half of the page.
        let words_w = self.measure(words, Face::Body, (self.w - side).max(1)).w;
        let place = Place {
            x: self.x,
            y: self.y,
            w: (words_w + side + self.px(6)).min(self.w),
            h,
        };
        let id = (self.window.number)(id);
        let kind = Kind::Tick { on: ticked };
        self.placer
            .put(kind, id, words, Face::Body, Ink::Plain, place);
        if let Some(last) = self.placer.out.last_mut() {
            last.enabled = on;
        }
        self.y += h + self.px(6);
        // Where the words of the box itself begin.
        self.before = Before::Belongs(self.px(17));
    }

    fn field(&mut self, field: &Field) {
        self.end_head();
        if self.before != Before::Nothing {
            self.y += self.px(4);
        }
        let at = (self.x, self.y);
        let name = (Face::Bold, Ink::Plain);
        self.y = self.placer.text(at, self.w, &field.name, name.0, name.1) + self.px(4);
        let (secret, fixed, text) = match &field.kind {
            FieldKind::Plain { text } => {
                let typed = (self.window.typed)(field.id);
                (false, false, typed.unwrap_or_else(|| text.clone()))
            }
            FieldKind::Secret => (true, false, String::new()),
            FieldKind::ReadOnly { text } => (false, true, text.clone()),
        };
        let place = Place {
            x: self.x,
            y: self.y,
            w: self.window.scale.with_text(FIELD).min(self.w),
            h: self.line_tall() + self.px(8),
        };
        let kind = Kind::Field {
            secret,
            fixed,
            most: field.most,
        };
        let id = (self.window.number)(field.id);
        self.placer
            .put(kind, id, &text, Face::Body, Ink::Plain, place);
        if let Some(last) = self.placer.out.last_mut() {
            last.enabled = field.on;
        }
        self.y += place.h + self.px(6);
        self.before = Before::Belongs(0);
    }

    fn list(&mut self, control: u16, heads: &[String], rows: &[crate::pages::ListRow]) {
        self.end_head();
        let pad = self.px(18);
        let wide = |text: &str| self.measure(text, Face::Body, i32::MAX).w + pad;
        let mut widths: Vec<i32> = heads.iter().map(|head| wide(head)).collect();
        for row in rows {
            // The box stands before the first text.
            let mut before = self.px(26);
            for (width, cell) in widths.iter_mut().zip(&row.cells) {
                *width = (*width).max(before + wide(cell));
                before = 0;
            }
        }
        // The last column takes what is left. Where there is too little, the widest one gives.
        let spare = self.w - widths.iter().sum::<i32>();
        let at = if spare >= 0 {
            widths.len().checked_sub(1)
        } else {
            let most = widths.iter().copied().max();
            widths.iter().position(|width| Some(*width) == most)
        };
        if let Some(width) = at.and_then(|at| widths.get_mut(at)) {
            *width = (*width + spare).max(self.px(40));
        }
        let line = self.line_tall();
        let row_tall = line + self.px(12);
        let table = Table {
            heads: heads.iter().cloned().zip(widths).collect(),
            rows: rows
                .iter()
                .map(|row| TableRow {
                    about: row.about,
                    ticked: row.ticked,
                    cells: row.cells.clone(),
                })
                .collect(),
            row_tall,
        };
        let count = i32::try_from(rows.len()).unwrap_or(i32::MAX);
        let place = Place {
            x: self.x,
            y: self.y,
            w: self.w,
            // The head has the height that Windows gives it, which is less than a row.
            h: (row_tall + self.px(4)).saturating_add(row_tall.saturating_mul(count)),
        };
        let id = (self.window.number)(Id::new(control));
        self.placer
            .put(Kind::Table, id, "", Face::Body, Ink::Plain, place);
        if let Some(last) = self.placer.out.last_mut() {
            last.table = Some(table);
        }
        self.y = place.bottom() + self.px(12);
        self.before = Before::Other;
    }

    fn long(&mut self, id: Id, text: &str, face: Face, tab: i32) {
        self.end_head();
        let tall = self.line_tall() * LEAST_LINES + std::mem::take(&mut self.spare);
        let place = Place {
            x: self.x,
            y: self.y,
            w: self.w,
            h: tall,
        };
        let id = (self.window.number)(id);
        self.placer
            .put(Kind::Long { tab }, id, text, face, Ink::Plain, place);
        self.y += tall + self.px(8);
        self.before = Before::Other;
    }

    /// Parts on a ground of their own. Buttons at the end stand beside what is above them, when
    /// there is room for both.
    fn panel(&mut self, panel: Panel, parts: &[Part]) {
        self.end_head();
        if self.before != Before::Nothing {
            self.y += self.px(5);
        }
        let (x, w, top) = (self.x, self.w, self.y);
        let (side, above) = (self.px(14), self.px(10));
        let before = self.placer.ground;
        let asked = std::mem::replace(&mut self.question, question(parts));
        self.placer.ground = match panel {
            Panel::Question => Ground::Question,
            Panel::Hint => Ground::Hint,
        };
        (self.x, self.w, self.y) = (x + side, (w - 2 * side).max(1), top + above);
        self.before = Before::Nothing;
        let (said, beside) = match parts.split_last() {
            Some((Part::Buttons(buttons), said)) => {
                let gap = self.px(BUTTON_GAP);
                let sizes = buttons
                    .iter()
                    .map(|one| self.placer.button_size(&one.words));
                let wide = sizes.map(|size| size.w + gap).sum::<i32>() - gap;
                if wide * 2 <= self.w {
                    (said, Some((buttons, wide)))
                } else {
                    (parts, None)
                }
            }
            _ => (parts, None),
        };
        let inner = (self.x, self.w, self.y);
        if let Some((_, wide)) = beside {
            self.w = (self.w - wide - self.px(16)).max(1);
        }
        for part in said {
            self.part(part);
        }
        // The last part left some room below it.
        let mut low = self.y - self.px(8);
        if let Some((buttons, wide)) = beside {
            let tall = buttons
                .iter()
                .map(|one| self.placer.button_size(&one.words).h)
                .max()
                .unwrap_or(0);
            low = low.max(inner.2 + tall);
            self.x = inner.0 + inner.1 - wide;
            self.w = wide;
            self.y = inner.2 + (low - inner.2 - tall) / 2;
            self.buttons(buttons);
        }
        let bottom = low + above;
        // It stands below its parts, so it comes after them.
        let ground = self.placer.ground;
        let place = Place {
            x,
            y: top,
            w,
            h: bottom - top,
        };
        self.placer.piece(ground, place);
        self.placer.ground = before;
        self.question = asked;
        (self.x, self.w, self.y) = (x, w, bottom + self.px(12));
        self.before = Before::Other;
    }
}

/// What a question among these parts asks: the texts that stand out. A dim one, such as the
/// time that is left, is not among them, because it may change every second.
fn question(parts: &[Part]) -> String {
    let texts = parts.iter().filter_map(|part| match part {
        Part::Text { look, text } | Part::Row { look, text, .. } if *look != Look::Dim => {
            Some(text.as_str())
        }
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

fn face_of(look: Look) -> (Face, Ink) {
    match look {
        Look::Plain => (Face::Body, Ink::Plain),
        Look::Bold => (Face::Bold, Ink::Plain),
        Look::Dim => (Face::Body, Ink::Dim),
        Look::Large => (Face::Headline, Ink::Plain),
        Look::Code => (Face::Code, Ink::Plain),
    }
}

/// The width of the column with the signs and their words, which is the same for all rows of
/// a page. 0 is a page without signs.
fn signs_width(page: &Page, window: &Window<'_>) -> i32 {
    let px = |units| window.scale.px(units);
    let wide = |text: &str, face| (window.measure)(text, face, i32::MAX).w;
    page.flat()
        .filter_map(|part| match part {
            Part::Row {
                mark,
                look: Look::Large,
                ..
            } => {
                let word = wide(&mark.word, Face::Bold);
                Some(word.max(wide(sign(mark.sign).0, Face::LargeSign)) + px(2))
            }
            Part::Row { mark, .. } => {
                Some(window.scale.with_text(SIGN) + wide(&mark.word, Face::Body) + px(2))
            }
            _ => None,
        })
        .max()
        .map_or(0, |widest| widest + px(SIGN_GAP))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{ListRow, LogRow};
    use crate::place::testkit::measure;

    fn number(id: Id) -> u16 {
        id.control + 1000 * u16::try_from(id.about).expect("a small number")
    }

    fn at(parts: Vec<Part>, scale: Scale, room: Size) -> (Vec<Placed>, i32) {
        let page = Page {
            mark: String::new(),
            parts,
        };
        let window = Window {
            measure: &measure(scale),
            scale,
            room,
            number: &number,
            typed: &|_| None,
        };
        places(&page, &window)
    }

    const PLAIN: Scale = Scale { dpi: 96, text: 100 };
    const ROOM: Size = Size { w: 660, h: 560 };

    fn placed(parts: Vec<Part>) -> Vec<Placed> {
        at(parts, PLAIN, ROOM).0
    }

    fn text(look: Look, text: &str) -> Part {
        Part::Text {
            look,
            text: text.to_string(),
        }
    }

    fn row(look: Look, sign: Sign, word: &str, text: &str, button: Option<&str>) -> Part {
        Part::Row {
            mark: Mark {
                sign,
                word: word.to_string(),
            },
            look,
            text: text.to_string(),
            button: button.map(|words| Button::new(Id::new(1), words)),
        }
    }

    fn rows() -> Vec<Part> {
        vec![
            row(
                Look::Large,
                Sign::Trouble,
                "Needs you",
                "The game reader does not run, and nothing is sent until it does",
                Some("Install it again"),
            ),
            text(Look::Dim, "Everything else is as it should be."),
            row(
                Look::Plain,
                Sign::Good,
                "Linked",
                "To the account of Alpha",
                Some("Unlink this PC"),
            ),
            row(
                Look::Plain,
                Sign::Nothing,
                "Off",
                "No messages to Home Assistant",
                None,
            ),
        ]
    }

    fn panel() -> Part {
        Part::Panel {
            panel: Panel::Question,
            parts: vec![
                text(Look::Bold, "New: Alpha, level 130"),
                text(Look::Dim, "Time left: 4:30"),
                Part::Buttons(vec![
                    Button::guarded(Id::about(3, 1), "Send it"),
                    Button::default(Id::about(4, 1), "Do not send it"),
                ]),
            ],
        }
    }

    fn all() -> Vec<Part> {
        let mut parts = rows();
        parts.extend([
            panel(),
            Part::List {
                control: 5,
                heads: ["Send this character", "Level"]
                    .map(str::to_string)
                    .to_vec(),
                rows: vec![ListRow {
                    about: 1,
                    ticked: true,
                    cells: vec!["Bravo".to_string(), "130".to_string()],
                }],
            },
            Part::Tick {
                id: Id::new(6),
                words: "Send new characters without asking me".to_string(),
                ticked: false,
                on: true,
            },
            text(Look::Dim, "You can still turn off each one of them."),
            Part::Field(Field {
                id: Id::new(7),
                name: "Address".to_string(),
                kind: FieldKind::Plain {
                    text: "http://homeassistant.local:8123".to_string(),
                },
                most: 200,
                on: true,
            }),
            Part::Link {
                id: Id::new(8),
                words: "Read the notice".to_string(),
            },
            Part::Buttons(vec![
                Button::new(Id::new(9), "Connect"),
                Button::new(Id::new(10), "Send a test message"),
                Button::new(Id::new(11), "Turn off"),
            ]),
            log(3),
        ]);
        parts
    }

    fn log(rows: usize) -> Part {
        let row = LogRow {
            time: "22:00:00".to_string(),
            text: "Sent".to_string(),
        };
        Part::Log {
            id: Id::new(12),
            rows: vec![row; rows],
        }
    }

    fn find<'a>(placed: &'a [Placed], text: &str) -> &'a Placed {
        let mut found = placed.iter().filter(|one| one.text == text);
        found.next().unwrap_or_else(|| panic!("no {text:?}"))
    }

    /// Whatever the scale and however narrow the window: nothing stands on something else,
    /// nothing is cut off at the side, and every text has the room it needs.
    #[test]
    fn nothing_overlaps_and_nothing_is_cut_off() {
        for dpi in [96, 120, 144, 216] {
            for text_size in [100, 150, 200] {
                let scale = Scale {
                    dpi,
                    text: text_size,
                };
                for w in [360, 660, 1200] {
                    let room = Size {
                        w: scale.with_text(w),
                        h: scale.px(500),
                    };
                    let (placed, tall) = at(all(), scale, room);
                    let told = |one: &Placed| format!("{one:?} at {scale:?} and {w}");
                    let solid: Vec<&Placed> = placed
                        .iter()
                        .filter(|one| !one.text.is_empty() || one.kind != Kind::Text)
                        .collect();
                    for (at, one) in solid.iter().enumerate() {
                        let place = one.place;
                        assert!(place.x >= 0 && place.y >= 0, "{}", told(one));
                        assert!(place.x + place.w <= room.w, "{}", told(one));
                        assert!(place.bottom() <= tall, "{}", told(one));
                        if one.kind == Kind::Text {
                            let needs = measure(scale)(&one.text, one.face, place.w);
                            assert!(needs.h <= place.h, "{}", told(one));
                        }
                        for other in solid.iter().skip(at + 1) {
                            let both = format!("{} and {}", told(one), told(other));
                            assert!(!place.touches(other.place), "{both}");
                        }
                    }
                }
            }
        }
    }

    /// A sign is a character with a word, and the texts beside all signs begin at one column.
    #[test]
    fn signs_stand_in_a_column() {
        let placed = placed(rows());

        let texts = [
            "The game reader does not run, and nothing is sent until it does",
            "Everything else is as it should be.",
            "To the account of Alpha",
            "No messages to Home Assistant",
        ];
        let columns = texts.map(|text| find(&placed, text).place.x);
        assert_eq!(columns, [columns[0]; 4]);
        for (glyph, word, ink) in [
            ("!", "Needs you", Ink::Amber),
            ("\u{2713}", "Linked", Ink::Green),
            ("\u{2212}", "Off", Ink::Dim),
        ] {
            assert_eq!(find(&placed, glyph).ink, ink);
            let word = find(&placed, word);
            assert_eq!(word.ink, ink);
            assert!(word.place.x + word.place.w < columns[0]);
        }
        let ends = ["Install it again", "Unlink this PC"].map(|words| {
            let place = find(&placed, words).place;
            place.x + place.w
        });
        assert_eq!(ends, [ROOM.w - SIDE; 2]);
    }

    /// Only a button that says yes to a question is guarded. It guards what is asked, and not
    /// the time that is left, which would begin its second anew with each second.
    #[test]
    fn a_yes_guards_its_question() {
        let first = placed(vec![text(Look::Bold, "Characters"), panel(), log(1)]);

        assert_eq!(
            find(&first, "Send it").guards.as_deref(),
            Some("New: Alpha, level 130")
        );
        let guarded = first.iter().filter(|one| one.guards.is_some()).count();
        assert_eq!(guarded, 1);
        let main = |words| matches!(find(&first, words).kind, Kind::Button { main: true });
        assert!(main("Do not send it"));
        assert!(!main("Send it"));
    }

    /// The coloured ground is behind everything of its panel and behind nothing else.
    #[test]
    fn a_panel_has_a_ground() {
        let placed = placed(vec![panel(), text(Look::Plain, "After it")]);
        let ground = placed
            .iter()
            .find(|one| one.text.is_empty() && one.ground == Ground::Question)
            .expect("a ground");

        for (words, inside) in [
            ("New: Alpha, level 130", true),
            ("Time left: 4:30", true),
            ("Send it", true),
            ("Do not send it", true),
            ("After it", false),
        ] {
            let one = find(&placed, words);
            assert_eq!(ground.place.touches(one.place), inside, "{words}");
            let on = [Ground::Page, Ground::Question][usize::from(inside)];
            assert_eq!(one.ground, on, "{words}");
        }
    }

    /// Buttons that do not fit beside each other stand below each other.
    #[test]
    fn buttons_go_on_in_the_next_row() {
        let buttons = || {
            vec![Part::Buttons(vec![
                Button::new(Id::new(1), "Connect"),
                Button::new(Id::new(2), "Send a test message"),
            ])]
        };
        let tops = |w| {
            let placed = at(buttons(), PLAIN, Size { w, h: 500 }).0;
            (placed[0].place.y, placed[1].place.y)
        };

        let wide = tops(660);
        assert_eq!(wide.0, wide.1);
        let narrow = tops(200);
        assert!(narrow.0 < narrow.1);
    }

    /// A log takes the room that is left in the window, so that it scrolls and the page does
    /// not. In a small window it keeps some lines, and the page scrolls.
    #[test]
    fn a_log_takes_the_room_that_is_left() {
        let parts = || vec![text(Look::Plain, "What happened"), log(200)];

        let (_, tall) = at(parts(), PLAIN, ROOM);
        assert_eq!(tall, ROOM.h);

        let (placed, tall) = at(parts(), PLAIN, Size { w: 660, h: 60 });
        let line = measure(PLAIN)("", Face::Body, 1).h;
        assert!(tall > 60);
        assert_eq!(placed.last().map(|one| one.place.h), Some(8 * line));
    }

    /// The columns fill the list, and each is as wide as its texts where there is room.
    #[test]
    fn the_columns_of_a_list_fill_it() {
        let list = |name: &str| {
            let placed = placed(vec![Part::List {
                control: 5,
                heads: ["Send this character", "Level"]
                    .map(str::to_string)
                    .to_vec(),
                rows: vec![ListRow {
                    about: 1,
                    ticked: true,
                    cells: vec![name.to_string(), "130".to_string()],
                }],
            }]);
            let table = placed[0].table.clone().expect("a table");
            let widths: Vec<i32> = table.heads.iter().map(|(_, width)| *width).collect();
            assert_eq!(widths.iter().sum::<i32>(), placed[0].place.w);
            widths
        };

        let needs = measure(PLAIN)("Charlie Charlie", Face::Body, i32::MAX).w;
        assert!(
            list("Charlie Charlie")[0] > needs + 20,
            "the box needs room too"
        );
        let long = list(&"Charlie ".repeat(40));
        assert!(long[1] > measure(PLAIN)("Level", Face::Body, i32::MAX).w);
    }

    /// What was typed comes back, and the page's own text stands there only at first.
    #[test]
    fn a_field_takes_what_was_typed() {
        let page = Page {
            mark: String::new(),
            parts: all(),
        };
        let window = Window {
            measure: &measure(PLAIN),
            scale: PLAIN,
            room: ROOM,
            number: &number,
            typed: &|id| (id == Id::new(7)).then(|| "http://example.com".to_string()),
        };

        let (placed, _) = places(&page, &window);

        find(&placed, "http://example.com");
    }
}
