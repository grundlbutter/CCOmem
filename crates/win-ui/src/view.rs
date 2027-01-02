//! What stands in the main window: the names of the pages on the left and the page on the
//! right.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::rc::Rc;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE};
use windows_sys::Win32::UI::Controls::{
    LVS_NOCOLUMNHEADER, LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, SendMessageW, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
    WM_SETFONT, WM_SETREDRAW, WS_CHILD, WS_CLIPSIBLINGS, WS_TABSTOP, WS_VISIBLE,
};

use crate::face::{Face, Fonts, Scale, Size, PAGE_TEXT};
use crate::page_places::{places, Window};
use crate::pages::{ButtonKind, Event, FieldKind, Id, Page, Part};
use crate::paint::Paint;
use crate::place::{Ground, Kind, Place};
use crate::sheet::{this_program, Done, Heard, Sheet};
use crate::table;
use crate::top::bar_width;
use crate::tray::Icons;

/// The inside of the window at first, and the least that it can be, in units.
pub(crate) const FIRST_SIZE: Size = Size { w: 880, h: 560 };
pub(crate) const LEAST_SIZE: Size = Size { w: 560, h: 340 };

/// The width of the list of the pages and the height of a name in it, in units.
const LIST: i32 = 178;
const NAME_TALL: i32 = 34;
/// The room before a name, beyond the little that Windows leaves itself.
const NAME_SIDE: i32 = 8;

/// The number of the list of the pages among the controls of the window.
pub(crate) const LIST_ID: u16 = 999;

/// The number of the first control of a page. The small numbers are taken: Windows itself
/// gives some of them a meaning.
const FIRST_ID: u16 = 1000;

/// What stands in the window.
pub(crate) struct View {
    window: HWND,
    list: HWND,
    pub(crate) sheet: Sheet,
    scale: Scale,
    fonts: Rc<Fonts>,
    paint: Rc<Paint>,
    icons: Icons,
    names: Vec<String>,
    /// The page on the screen: its number and what stands on it.
    pub(crate) which: usize,
    pub(crate) page: Page,
    /// Every control that was ever shown. Its place here makes its number.
    ids: RefCell<Vec<Id>>,
    /// What stood in the fields of the pages that were left.
    typed: HashMap<usize, Vec<(Id, String)>>,
}

impl View {
    /// An empty view in `window`.
    pub(crate) fn new(window: HWND, scale: Scale, heard: Heard) -> Option<View> {
        let fonts = Rc::new(Fonts::new(scale, PAGE_TEXT));
        let paint = Rc::new(Paint::now());
        let style = LVS_REPORT | LVS_SINGLESEL | LVS_NOCOLUMNHEADER | LVS_SHOWSELALWAYS;
        // SAFETY: the classes are Windows' own, which version 6 brings. The number stands in the
        // place of a menu, as Windows wants it for a control.
        let list = unsafe {
            // Nobody sees this text. A screen reader calls a control by the text before it.
            CreateWindowExW(
                0,
                w!("Static"),
                w!("Pages"),
                WS_CHILD,
                0,
                0,
                0,
                0,
                window,
                null_mut(),
                this_program(),
                null(),
            );
            CreateWindowExW(
                0,
                w!("SysListView32"),
                w!("Pages"),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_TABSTOP | style,
                0,
                0,
                0,
                0,
                window,
                std::ptr::without_provenance_mut(usize::from(LIST_ID)),
                this_program(),
                null(),
            )
        };
        if list.is_null() {
            return None;
        }
        table::begin(list, false);
        let (letters, colours) = (Rc::clone(&fonts), Rc::clone(&paint));
        let sheet = Sheet::new(window, Ground::Page, heard, letters, colours)?;
        let mut view = View {
            window,
            list,
            sheet,
            scale,
            fonts: Rc::clone(&fonts),
            paint,
            icons: Icons::default(),
            names: Vec::new(),
            which: 0,
            page: Page::default(),
            ids: RefCell::default(),
            typed: HashMap::new(),
        };
        view.dress();
        view.set_scale(scale);
        Some(view)
    }

    /// Gives the list its colours.
    fn dress(&self) {
        table::dress(self.list, &self.paint, Ground::Edge);
    }

    /// Makes everything as large as this scale says. The places follow with
    /// [`stand`](Self::stand).
    fn set_scale(&mut self, scale: Scale) {
        let fonts = Rc::new(Fonts::new(scale, PAGE_TEXT));
        // SAFETY: the list borrows the letters, which live until this view gives it others.
        unsafe { SendMessageW(self.list, WM_SETFONT, fonts.get(Face::Body).addr(), 1) };
        table::set_row_tall(self.list, scale.px(NAME_SIDE), scale.with_text(NAME_TALL));
        self.sheet.set_fonts(Rc::clone(&fonts));
        self.fonts = fonts;
        self.scale = scale;
        self.icons = Icons::of(self.window, scale.dpi);
    }

    /// Takes another scale and the colours of now, where they differ.
    pub(crate) fn renew(&mut self, scale: Scale, now: u64) {
        let paint = Paint::now();
        if !paint.same(&self.paint) {
            self.paint = Rc::new(paint);
            self.dress();
            self.sheet.set_paint(Rc::clone(&self.paint));
            // SAFETY: the window is the one of this view. Without a place, all of it is meant.
            unsafe { RedrawWindow(self.window, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE) };
        }
        if scale != self.scale {
            self.set_scale(scale);
        }
        self.stand(now);
    }

    /// The parts of the window: the list, the line beside it and the page.
    fn parts(&self) -> [Place; 3] {
        let mut inside = RECT::default();
        // SAFETY: the call writes one `RECT`.
        unsafe { GetClientRect(self.window, &mut inside) };
        let (w, h) = (inside.right, inside.bottom);
        let list = self.scale.with_text(LIST).min(w / 3);
        let line = self.scale.px(1).max(1);
        let x = list + line;
        [
            Place {
                x: 0,
                y: 0,
                w: list,
                h,
            },
            Place {
                x: list,
                y: 0,
                w: line,
                h,
            },
            Place {
                x,
                y: 0,
                w: (w - x).max(0),
                h,
            },
        ]
    }

    /// The place of the line beside the list, for who draws the ground of the window.
    pub(crate) fn line(&self) -> Place {
        let [_, line, _] = self.parts();
        line
    }

    pub(crate) fn paint(&self) -> Rc<Paint> {
        Rc::clone(&self.paint)
    }

    /// Puts everything to its place, as large as the window is now.
    pub(crate) fn stand(&mut self, now: u64) {
        let [list, _, page] = self.parts();
        let above = self.scale.px(8);
        // SAFETY: the list is this view's own. No pointer is passed.
        unsafe {
            let how = SWP_NOZORDER | SWP_NOACTIVATE;
            let h = (list.h - above).max(0);
            SetWindowPos(self.list, null_mut(), 0, above, list.w, h, how);
        }
        let names = self.names.clone();
        if !names.is_empty() {
            table::fill_names(self.list, &names, &names, list.w);
        }
        self.sheet.stand(page.x, page.y, page.w, page.h);
        self.draw(&HashMap::new(), now);
    }

    /// Works the page out and shows it. It gives `false` when no control of it takes the
    /// keyboard that one of them had.
    fn draw(&mut self, typed: &HashMap<Id, String>, now: u64) -> bool {
        let [.., part] = self.parts();
        let fonts = Rc::clone(&self.fonts);
        let window = Window {
            measure: &|text, face, width| fonts.measure(text, face, width),
            scale: self.scale,
            // The room for the scroll bar is always left free, so that nothing moves to the
            // side when it comes.
            room: Size {
                w: part.w - bar_width(self.scale.dpi),
                h: part.h,
            },
            number: &|id| self.number(id),
            typed: &|id| typed.get(&id).cloned(),
        };
        let (placed, tall) = places(&self.page, &window);
        self.sheet.show(placed, tall, now)
    }

    /// Shows this page, which is another one than before when `which` says so.
    pub(crate) fn show(&mut self, names: Vec<String>, which: usize, page: Page, now: u64) {
        if names != self.names {
            let [list, ..] = self.parts();
            table::fill_names(self.list, &self.names, &names, list.w);
            self.names = names;
        }
        if table::selected(self.list) != Some(which) {
            table::select(self.list, which);
        }
        if which == self.which {
            self.page = page;
            if !self.draw(&HashMap::new(), now) {
                self.focus_list();
            }
            return;
        }
        self.leave();
        let had_keyboard = self.sheet.focused().is_some();
        self.which = which;
        self.page = page;
        let typed = self.typed.remove(&which).unwrap_or_default();
        // The old page goes and the new one comes at once.
        //
        // SAFETY: the window is the one of the page, which is this view's own.
        unsafe { SendMessageW(self.sheet.window(), WM_SETREDRAW, 0, 0) };
        self.sheet.turn();
        self.draw(&typed.into_iter().collect(), now);
        // SAFETY: as above. Without a place, all of it is meant.
        unsafe {
            SendMessageW(self.sheet.window(), WM_SETREDRAW, 1, 0);
            let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
            RedrawWindow(self.sheet.window(), null(), null_mut(), all);
        }
        if had_keyboard && !self.sheet.focus_first() {
            self.focus_list();
        }
    }

    /// Keeps what was typed on this page, but for the secrets, which are emptied.
    fn leave(&mut self) {
        self.forget_secrets();
        let typed: Vec<(Id, String)> = self
            .page
            .flat()
            .filter_map(|part| match part {
                Part::Field(field) if matches!(field.kind, FieldKind::Plain { .. }) => {
                    Some((field.id, self.typed(field.id)))
                }
                _ => None,
            })
            .collect();
        self.typed.insert(self.which, typed);
    }

    /// Empties every field for a secret.
    pub(crate) fn forget_secrets(&self) {
        self.sheet.forget_secrets();
    }

    pub(crate) fn focus_list(&self) {
        // SAFETY: the list is this view's own.
        unsafe { SetFocus(self.list) };
    }

    /// The number of a control for Windows. It stays the same as long as the window is there.
    fn number(&self, id: Id) -> u16 {
        let mut ids = self.ids.borrow_mut();
        let at = match ids.iter().position(|one| *one == id) {
            Some(at) => at,
            None => {
                ids.push(id);
                ids.len() - 1
            }
        };
        u16::try_from(at)
            .ok()
            .and_then(|at| FIRST_ID.checked_add(at))
            .unwrap_or(0)
    }

    pub(crate) fn id_of(&self, number: u16) -> Option<Id> {
        let at = usize::from(number.checked_sub(FIRST_ID)?);
        self.ids.borrow().get(at).copied()
    }

    /// The number of the button that Enter presses, when it can be pressed.
    pub(crate) fn main_button(&self) -> Option<u16> {
        let buttons = self.page.flat().flat_map(|part| match part {
            Part::Buttons(buttons) => buttons.as_slice(),
            Part::Row { button, .. } => button.as_slice(),
            _ => &[],
        });
        let mut main = buttons.filter(|one| one.kind == ButtonKind::Default && one.on);
        main.next().map(|button| self.number(button.id))
    }

    /// What a field of the page on the screen holds.
    pub(crate) fn typed(&self, id: Id) -> String {
        self.sheet.typed(self.number(id))
    }

    /// Puts a text into a field, also into one of a page that the person left.
    pub(crate) fn put(&mut self, id: Id, text: &str) {
        self.sheet.put(self.number(id), text);
        for (field, typed) in self.typed.values_mut().flatten() {
            if *field == id {
                *typed = text.to_string();
            }
        }
    }

    /// What a person did with a control, as the program hears it. Nothing, where that control
    /// has only just come to where they clicked.
    pub(crate) fn event(&self, done: Done, now: u64) -> Option<Event> {
        let mark = self.page.mark.clone();
        let (number, yes) = match done {
            Done::Pressed(number) => (number, self.sheet.ticked(number)),
            Done::Row { id, on, .. } => (id, on),
            Done::Typed(number) => return self.id_of(number).map(Event::Typed),
        };
        if !self.sheet.settled(number, yes, now) {
            return None;
        }
        match done {
            Done::Pressed(number) => {
                let window = self.sheet.window_of(number)?;
                let placed = self.sheet.placed_of(window)?;
                let id = self.id_of(number)?;
                match placed.kind {
                    _ if !self.sheet.usable(number) => None,
                    Kind::Button { .. } | Kind::Link => Some(Event::Pressed { id, mark }),
                    Kind::Tick { .. } => {
                        let on = self.sheet.ticked(number);
                        Some(Event::Ticked { id, on, mark })
                    }
                    _ => None,
                }
            }
            Done::Typed(_) => None,
            Done::Row { id, about, on } => {
                let id = Id::about(self.id_of(id)?.control, about);
                Some(Event::Ticked { id, on, mark })
            }
        }
    }
}
