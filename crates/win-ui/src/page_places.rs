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
            self.y = self.placer.text(at, self.w - by, text, face, ink) + self.px(3);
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
        let button_w = button.map_or(0, |one| {
            self.placer.button_size(&one.words).w + self.px(SIGN_GAP)
        });
        let at = (x + signs, top + self.px(3));
        let text_w = (w - signs - button_w).max(1);
        let text_low = self
            .placer
            .text(at, text_w, text, Face::Headline, Ink::Plain);
        self.y = text_low + self.px(2);
        let mut lowest = low;
        if let Some(button) = button {
            let size = self.placer.button_size(&button.words);
            self.button(button, x + w - size.w, top + self.px(4), size);
            lowest = lowest.max(top + self.px(4) + size.h);
        }
        // What is said below the line stands beside the word of the sign.
        self.before = Before::Head;
        self.head_low = lowest;
    }

    fn row(&mut self, mark: &Mark, look: Look, text: &str, button: Option<&Button>) {
        self.end_head();
        if self.before == Before::Row {
            self.y = self.placer.line(self.x, self.y, self.w);
        }
        let (glyph, ink) = sign(mark.sign);
        let (face, text_ink) = face_of(look);
        let size = button.map(|one| self.placer.button_size(&one.words));
        let button_w = size.map_or(0, |size| size.w + self.px(SIGN_GAP));
        let text_w = (self.w - self.signs - button_w).max(1);
        let glyph_w = self.window.scale.with_text(SIGN);
        let glyph_h = self.measure(glyph, Face::Sign, i32::MAX).h;
        let line = self.line_tall();
        let text_h = self.measure(text, face, text_w).h;
        let inner = text_h
            .max(glyph_h)
            .max(size.map_or(0, |size| size.h))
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
        if let (Some(button), Some(size)) = (button, size) {
            let at = (x + self.w - size.w, top + (inner - size.h) / 2);
            self.button(button, at.0, at.1, size);
        }
        self.y = top + inner + (top - self.y);
        self.before = Before::Row;
    }

    fn button(&mut self, button: &Button, x: i32, y: i32, size: Size) {
        let main = button.kind == ButtonKind::Default;
        let place = Place {
            x,
            y,
            w: size.w,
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
        let side = self.px(TICK_SIDE);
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
        if let Some(first) = widths.first_mut() {
            *first = (*first).max(self.px(44));
        }
        for row in rows {
            for (width, cell) in widths.iter_mut().skip(1).zip(&row.cells) {
                *width = (*width).max(wide(cell));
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
