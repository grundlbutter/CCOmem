//! A part of a window with the controls of Windows on it, made from plain data.
//!
//! It is drawn again by giving it the new data. What stays the same is left alone: so the
//! control with the keyboard keeps it, a field keeps its text and its caret, and the page stays
//! where the person scrolled it to.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::mem::size_of;
use std::ptr::{null, null_mut, without_provenance_mut};
use std::rc::Rc;
use std::sync::OnceLock;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{FillRect, InvalidateRect, SetBkColor, SetTextColor, HDC};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    SetScrollInfo, BST_CHECKED, BST_UNCHECKED, EM_SETLIMITTEXT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetNextDlgTabItem, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, RegisterClassExW,
    ScrollWindowEx, SendMessageW, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, BM_GETCHECK,
    BM_SETCHECK, BM_SETSTYLE, BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_MULTILINE,
    BS_PUSHBUTTON, BS_TOP, CREATESTRUCTW, EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE,
    ES_PASSWORD, ES_READONLY, GWLP_USERDATA, GW_CHILD, GW_HWNDNEXT, HWND_TOP, IDC_ARROW, SB_BOTTOM,
    SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO,
    SIF_PAGE, SIF_POS, SIF_RANGE, SIF_TRACKPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_ERASE, SW_INVALIDATE, SW_SCROLLCHILDREN, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_MOUSEWHEEL, WM_NCCREATE, WM_SETFONT,
    WM_VSCROLL, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE,
    WS_EX_CONTROLPARENT, WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::face::Fonts;
use crate::layout::wide;
use crate::paint::Paint;
use crate::place::{kept, scrolled, Ground, Ink, Kind, Placed, Scroll};

/// The most characters that a field takes.
const LONGEST_TYPED: usize = 4096;

/// How long a guarded button takes nothing, in milliseconds.
pub(crate) const GUARD: u64 = 1000;

/// What a person did with a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Done {
    /// They pressed the button, or changed the box, with this number.
    Pressed(u16),
    /// They changed the text of the field with this number.
    Typed(u16),
}

/// What people did, in order, until the window gets to it.
pub(crate) type Heard = Rc<RefCell<VecDeque<Done>>>;

/// What the window's own function needs. It only ever reads and sets single values, because
/// Windows calls it again while it is at work.
struct Inner {
    heard: Heard,
    /// The program itself changes a control, so nothing is heard.
    quiet: Cell<bool>,
    ground: Ground,
    paint: RefCell<Rc<Paint>>,
    /// The row of the page that stands at the top.
    top: Cell<i32>,
    /// How high the page is.
    tall: Cell<i32>,
    /// The height of a line of text, by which the arrows of the scroll bar move.
    line: Cell<i32>,
    /// Turns of the mouse wheel that were too small to move a line.
    wheel: Cell<i32>,
}

/// One control, and what it was made from.
struct Control {
    placed: Placed,
    window: HWND,
    /// Until when it takes no click and no key.
    guarded_until: Option<u64>,
}

/// A part of a window with controls on it.
pub(crate) struct Sheet {
    window: HWND,
    inner: Rc<Inner>,
    controls: Vec<Control>,
    fonts: Rc<Fonts>,
    /// The control that had the keyboard when it stopped taking any. It gets it back.
    lost: Option<u16>,
}

/// This program, as Windows asks for it when a window is made.
pub(crate) fn this_program() -> HINSTANCE {
    // SAFETY: without a name the call gives the file that the program was started from.
    unsafe { GetModuleHandleW(null()) }
}

/// Registers the class of these parts once.
fn class() -> *const u16 {
    static MADE: OnceLock<u16> = OnceLock::new();
    let name = w!("CCOmem.Sheet");
    MADE.get_or_init(|| {
        // SAFETY: the cursor is one of Windows' own, which is never let go. The class is a
        // whole `WNDCLASSEXW` that says its size, and its function has the signature of one.
        unsafe {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(hear),
                hInstance: this_program(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: name,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&class)
        }
    });
    name
}

impl Sheet {
    /// Makes an empty part in `parent`. It has no size yet.
    pub(crate) fn new(
        parent: HWND,
        ground: Ground,
        heard: Heard,
        fonts: Rc<Fonts>,
        paint: Rc<Paint>,
    ) -> Option<Sheet> {
        let inner = Rc::new(Inner {
            heard,
            quiet: Cell::new(false),
            ground,
            paint: RefCell::new(paint),
            top: Cell::new(0),
            tall: Cell::new(0),
            line: Cell::new(16),
            wheel: Cell::new(0),
        });
        // SAFETY: the class was registered. The window gets a pointer to `inner`, which lives
        // for as long as this value, and the window is gone before it: see `drop`.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class(),
                null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_VSCROLL,
                0,
                0,
                0,
                0,
                parent,
                null_mut(),
                this_program(),
                Rc::as_ptr(&inner).cast(),
            )
        };
        let sheet = Sheet {
            window,
            inner,
            controls: Vec::new(),
            fonts,
            lost: None,
        };
        if window.is_null() {
            return None;
        }
        sheet.show_bar();
        Some(sheet)
    }

    pub(crate) fn window(&self) -> HWND {
        self.window
    }

    /// Moves and sizes the part inside its window.
    pub(crate) fn stand(&self, x: i32, y: i32, w: i32, h: i32) {
        // SAFETY: the window is this value's own. No pointer is passed.
        unsafe {
            SetWindowPos(
                self.window,
                null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        self.scroll(Scroll::By(0));
        self.show_bar();
    }

    /// Takes new letters. The old ones must live until this returns.
    pub(crate) fn set_fonts(&mut self, fonts: Rc<Fonts>) {
        for control in &self.controls {
            send_font(control.window, &fonts, &control.placed);
        }
        self.fonts = fonts;
        self.inner
            .line
            .set(self.fonts.measure("", crate::face::Face::Body, 100).h);
    }

    /// Takes new colours and draws everything with them.
    pub(crate) fn set_paint(&self, paint: Rc<Paint>) {
        let before = self.inner.paint.replace(paint);
        self.draw_all();
        drop(before);
    }

    fn draw_all(&self) {
        for window in self
            .controls
            .iter()
            .map(|one| one.window)
            .chain([self.window])
        {
            // SAFETY: the windows are this value's own. Without a place, all of it is meant.
            unsafe { InvalidateRect(window, null(), 1) };
        }
    }

    /// Shows these controls on a page that is `tall` pixels high. `now` is the time in
    /// milliseconds, for the guarded buttons.
    ///
    /// A box stands as the data says. The text of a field is set only when the data says
    /// another one than before, so what a person typed stays.
    pub(crate) fn show(&mut self, new: Vec<Placed>, tall: i32, now: u64) {
        self.inner.quiet.set(true);
        let focused = self.focused();
        let old: Vec<Placed> = self.controls.iter().map(|one| one.placed.clone()).collect();
        let kept = kept(&old, &new);
        let mut before: Vec<Option<Control>> = self.controls.drain(..).map(Some).collect();
        let top = self.inner.top.get();
        let mut controls = Vec::with_capacity(new.len());
        for (placed, from) in new.into_iter().zip(kept) {
            let control = match from
                .and_then(|at| before.get_mut(at))
                .and_then(Option::take)
            {
                Some(control) => self.change(control, placed, top, now),
                None => self.make(placed, top, now),
            };
            controls.extend(control);
        }
        for control in before.into_iter().flatten() {
            // SAFETY: the control was made by this value and is used nowhere else any more.
            unsafe { DestroyWindow(control.window) };
        }
        self.controls = controls;
        self.order();
        if self.inner.tall.replace(tall) != tall {
            self.scroll(Scroll::By(0));
            self.show_bar();
        }
        self.keep_focus(focused);
        self.inner.quiet.set(false);
    }

    /// Makes a control.
    fn make(&self, placed: Placed, top: i32, now: u64) -> Option<Control> {
        // The styles of each class are numbers of their own, and Windows takes them together
        // with those of every window.
        let (class, own, edge) = match placed.kind {
            Kind::Text => (w!("Static"), SS_NOPREFIX | SS_EDITCONTROL, 0),
            Kind::Button { main } => (w!("Button"), push_style(main) | WS_TABSTOP, 0),
            Kind::Tick { .. } => (
                w!("Button"),
                (BS_AUTOCHECKBOX | BS_MULTILINE | BS_TOP) as u32 | WS_TABSTOP,
                0,
            ),
            Kind::Field { secret } => (
                w!("Edit"),
                (ES_AUTOHSCROLL | if secret { ES_PASSWORD } else { 0 }) as u32 | WS_TABSTOP,
                WS_EX_CLIENTEDGE,
            ),
            Kind::Long => (
                w!("Edit"),
                (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32 | WS_VSCROLL | WS_TABSTOP,
                WS_EX_CLIENTEDGE,
            ),
        };
        let group = if placed.follows { 0 } else { WS_GROUP };
        let text = shown(&placed);
        let place = placed.place;
        // SAFETY: the class is one of Windows' own, the text ends with a zero and lives until
        // the call returns, and the number stands in the place of a menu, as Windows wants it
        // for a control.
        let window = unsafe {
            CreateWindowExW(
                edge,
                class,
                text.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | group | own,
                place.x,
                place.y - top,
                place.w,
                place.h,
                self.window,
                without_provenance_mut(usize::from(placed.id)),
                this_program(),
                null(),
            )
        };
        if window.is_null() {
            return None;
        }
        // SAFETY: the control was just made. None of these messages carries a pointer.
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, colours_of(&placed));
            match placed.kind {
                Kind::Field { .. } => {
                    SendMessageW(window, EM_SETLIMITTEXT, LONGEST_TYPED, 0);
                }
                Kind::Tick { on } => set_tick(window, on),
                _ => {}
            }
        }
        send_font(window, &self.fonts, &placed);
        let guarded_until = placed.guarded.then_some(now.saturating_add(GUARD));
        set_enabled(window, placed.enabled && guarded_until.is_none());
        Some(Control {
            placed,
            window,
            guarded_until,
        })
    }

    /// Changes a control to what the data says now, and touches nothing that is right already.
    fn change(&self, control: Control, new: Placed, top: i32, now: u64) -> Option<Control> {
        let Control {
            placed: old,
            window,
            mut guarded_until,
        } = control;
        // SAFETY: the control is this value's own, and the text ends with a zero and lives
        // until the call returns. The messages carry no pointer.
        unsafe {
            if old.text != new.text {
                SetWindowTextW(window, shown(&new).as_ptr());
            }
            if old.place != new.place {
                let place = new.place;
                let (x, y) = (place.x, place.y - top);
                let how = SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, null_mut(), x, y, place.w, place.h, how);
            }
            if colours_of(&old) != colours_of(&new) {
                SetWindowLongPtrW(window, GWLP_USERDATA, colours_of(&new));
                InvalidateRect(window, null(), 1);
            }
            match new.kind {
                Kind::Tick { on } if ticked(window) != on => set_tick(window, on),
                Kind::Button { main } if old.kind != new.kind => {
                    SendMessageW(window, BM_SETSTYLE, push_style(main) as usize, 1);
                }
                _ => {}
            }
        }
        if old.face != new.face {
            send_font(window, &self.fonts, &new);
        }
        // A question under which the button moved or that asks something else begins anew.
        let moved = old.place != new.place || old.text != new.text || !old.guarded;
        guarded_until = match (new.guarded, guarded_until) {
            (false, _) => None,
            (true, _) if moved => Some(now.saturating_add(GUARD)),
            (true, until) => until,
        };
        let usable = new.enabled && guarded_until.is_none();
        if usable != (old.enabled && control.guarded_until.is_none()) {
            set_enabled(window, usable);
        }
        Some(Control {
            placed: new,
            window,
            guarded_until,
        })
    }

    /// Puts the controls into the order of the data, which is the order of the Tab key.
    fn order(&self) {
        let mut before: HWND = null_mut();
        for control in &self.controls {
            // SAFETY: all of these are controls of this part. No pointer is passed.
            unsafe {
                let (next, after) = if before.is_null() {
                    (GetWindow(self.window, GW_CHILD), HWND_TOP)
                } else {
                    (GetWindow(before, GW_HWNDNEXT), before)
                };
                if next != control.window {
                    let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                    SetWindowPos(control.window, after, 0, 0, 0, 0, how);
                }
            }
            before = control.window;
        }
    }

    /// The number of the control that has the keyboard.
    pub(crate) fn focused(&self) -> Option<u16> {
        // SAFETY: the call takes nothing.
        let focus = unsafe { GetFocus() };
        self.controls
            .iter()
            .find(|one| one.window == focus && one.placed.id != 0)
            .map(|one| one.placed.id)
    }

    /// Gives the keyboard on when the control that had it is gone or takes none any more, so
    /// that a person without a mouse is not left standing. When it takes the keyboard again
    /// and the person did nothing else meanwhile, it gets it back.
    fn keep_focus(&mut self, before: Option<u16>) {
        let usable = |id: u16| {
            self.controls
                .iter()
                .any(|one| one.placed.id == id && takes(one))
        };
        match (before, self.lost) {
            (Some(id), _) if usable(id) => self.lost = None,
            (Some(id), _) => {
                self.lost = Some(id);
                self.focus_first();
            }
            (None, _) => {}
        }
        if let (Some(lost), Some(now)) = (self.lost, self.focused()) {
            if lost != now && usable(lost) {
                self.lost = None;
                self.focus(lost);
            }
        }
    }

    /// Gives the keyboard to the first control that takes it.
    pub(crate) fn focus_first(&self) -> bool {
        match self.controls.iter().find(|one| takes(one)) {
            Some(one) => {
                // SAFETY: the control is this value's own.
                unsafe { SetFocus(one.window) };
                true
            }
            None => false,
        }
    }

    /// Gives the keyboard to the control with this number.
    pub(crate) fn focus(&self, id: u16) {
        if let Some(control) = self.control(id) {
            // SAFETY: the control is this value's own.
            unsafe { SetFocus(control.window) };
        }
    }

    fn control(&self, id: u16) -> Option<&Control> {
        self.controls
            .iter()
            .find(|one| id != 0 && one.placed.id == id)
    }

    /// The window of the control with this number.
    pub(crate) fn window_of(&self, id: u16) -> Option<HWND> {
        self.control(id).map(|one| one.window)
    }

    /// The control of this window, as the data has it.
    pub(crate) fn placed_of(&self, window: HWND) -> Option<&Placed> {
        self.controls
            .iter()
            .find(|one| one.window == window)
            .map(|one| &one.placed)
    }

    /// Whether the control with this number takes a click now.
    pub(crate) fn usable(&self, id: u16) -> bool {
        self.control(id).is_some_and(takes)
    }

    /// Whether the box with this number is ticked now.
    pub(crate) fn ticked(&self, id: u16) -> bool {
        // SAFETY: the control is this value's own, and the message carries nothing.
        self.control(id)
            .is_some_and(|one| unsafe { ticked(one.window) })
    }

    /// The text that stands in the field with this number now.
    pub(crate) fn typed(&self, id: u16) -> String {
        match self.control(id) {
            Some(one) if matches!(one.placed.kind, Kind::Field { .. }) => text_of(one.window),
            _ => String::new(),
        }
    }

    /// Puts a text into the field with this number. Nobody hears of it as if it were typed.
    pub(crate) fn put(&self, id: u16, text: &str) {
        let Some(one) = self.control(id) else {
            return;
        };
        if matches!(one.placed.kind, Kind::Field { .. }) {
            let was = self.inner.quiet.replace(true);
            // SAFETY: the text ends with a zero and lives until the call returns.
            unsafe { SetWindowTextW(one.window, wide(text).as_ptr()) };
            self.inner.quiet.set(was);
        }
    }

    /// Empties every field for a secret.
    pub(crate) fn forget_secrets(&self) {
        for one in &self.controls {
            if one.placed.kind == (Kind::Field { secret: true }) {
                self.put(one.placed.id, "");
            }
        }
    }

    /// Lets the guarded buttons take clicks whose time is over. Gives whether others wait.
    pub(crate) fn end_guards(&mut self, now: u64) -> bool {
        let mut waiting = false;
        for control in &mut self.controls {
            match control.guarded_until {
                Some(until) if until <= now => {
                    control.guarded_until = None;
                    set_enabled(control.window, control.placed.enabled);
                }
                Some(_) => waiting = true,
                None => {}
            }
        }
        waiting
    }

    /// Lets the time of every guarded button begin anew, because the window was just shown.
    pub(crate) fn begin_guards(&mut self, now: u64) {
        for control in &mut self.controls {
            if control.placed.guarded {
                control.guarded_until = Some(now.saturating_add(GUARD));
                set_enabled(control.window, false);
            }
        }
    }

    /// Scrolls the page.
    pub(crate) fn scroll(&self, what: Scroll) {
        scroll(self.window, &self.inner, what);
    }

    /// Scrolls by one window down or up.
    pub(crate) fn scroll_page(&self, down: bool) {
        let rows = (height(self.window) - self.inner.line.get()).max(1);
        self.scroll(Scroll::By(if down { rows } else { -rows }));
    }

    /// Scrolls so far that the control of this window is seen, when it is one of this part.
    pub(crate) fn bring_into_sight(&self, window: HWND) {
        if let Some(placed) = self.placed_of(window) {
            let (y, h) = (placed.place.y, placed.place.h);
            self.scroll(Scroll::Show { y, h });
        }
    }

    /// The row of the page that stands at the top, and how high the page is.
    #[cfg(test)]
    pub(crate) fn scrolled_to(&self) -> (i32, i32) {
        (self.inner.top.get(), self.inner.tall.get())
    }

    /// Shows the scroll bar as the page stands.
    fn show_bar(&self) {
        show_bar(self.window, &self.inner);
    }

    /// Every control: what it was made from, and its window.
    #[cfg(test)]
    pub(crate) fn all(&self) -> Vec<(Placed, HWND)> {
        self.controls
            .iter()
            .map(|one| (one.placed.clone(), one.window))
            .collect()
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: the window is this value's own. Its controls go with it, and afterwards
        // nothing of Windows holds the pointer to `inner` or the letters and brushes.
        unsafe { DestroyWindow(self.window) };
    }
}

/// Whether a control takes the keyboard and clicks now.
fn takes(control: &Control) -> bool {
    control.placed.kind != Kind::Text && control.placed.enabled && control.guarded_until.is_none()
}

/// Styles of a text that `windows-sys` has among others: an `&` is a letter like every other,
/// and a word that is longer than a line goes on in the next one.
const SS_NOPREFIX: u32 = 0x80;
const SS_EDITCONTROL: u32 = 0x2000;

/// The style of a button, and of the one that Enter presses.
fn push_style(main: bool) -> u32 {
    let style = if main {
        BS_DEFPUSHBUTTON
    } else {
        BS_PUSHBUTTON
    };
    (style | BS_MULTILINE) as u32
}

/// The words of a control as Windows takes them. On a button and beside a box Windows reads
/// one `&` as the mark of a key and two as the letter. A long text has lines that end as
/// Windows wants them in a field.
fn shown(placed: &Placed) -> Vec<u16> {
    match placed.kind {
        Kind::Button { .. } | Kind::Tick { .. } => wide(&placed.text.replace('&', "&&")),
        Kind::Long => wide(&placed.text.replace("\r\n", "\n").replace('\n', "\r\n")),
        Kind::Text | Kind::Field { .. } => wide(&placed.text),
    }
}

/// The ink and the ground of a control as one number, which the control keeps.
fn colours_of(placed: &Placed) -> isize {
    let ink = match placed.ink {
        Ink::Plain => 0,
        Ink::Dim => 1,
        Ink::Blue => 2,
        Ink::Green => 3,
        Ink::Amber => 4,
    };
    let ground = match placed.ground {
        Ground::Page => 0,
        Ground::Edge => 1,
        Ground::Question => 2,
        Ground::Hint => 3,
        Ground::Line => 4,
    };
    ink | (ground << 4)
}

/// The ink and the ground that [`colours_of`] made a number from.
fn colours_from(number: isize) -> (Ink, Ground) {
    let ink = match number & 0xf {
        1 => Ink::Dim,
        2 => Ink::Blue,
        3 => Ink::Green,
        4 => Ink::Amber,
        _ => Ink::Plain,
    };
    let ground = match number >> 4 {
        1 => Ground::Edge,
        2 => Ground::Question,
        3 => Ground::Hint,
        4 => Ground::Line,
        _ => Ground::Page,
    };
    (ink, ground)
}

fn send_font(window: HWND, fonts: &Fonts, placed: &Placed) {
    // SAFETY: the letters live as long as `fonts`, which the part keeps for as long as its
    // controls. A control only borrows them.
    unsafe { SendMessageW(window, WM_SETFONT, fonts.get(placed.face).addr(), 1) };
}

fn set_enabled(window: HWND, enabled: bool) {
    // SAFETY: the call takes a window and a number.
    unsafe { EnableWindow(window, i32::from(enabled)) };
}

/// # Safety
///
/// `window` is a box.
unsafe fn set_tick(window: HWND, on: bool) {
    let state = if on { BST_CHECKED } else { BST_UNCHECKED };
    // SAFETY: the message carries a number.
    unsafe { SendMessageW(window, BM_SETCHECK, state as usize, 0) };
}

/// # Safety
///
/// `window` is a box.
unsafe fn ticked(window: HWND) -> bool {
    // SAFETY: the message carries nothing.
    unsafe { SendMessageW(window, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
}

/// The text of a window of this program.
pub(crate) fn text_of(window: HWND) -> String {
    // SAFETY: the call writes at most as many units as `text` has, an ending zero among them.
    unsafe {
        let length = usize::try_from(GetWindowTextLengthW(window)).unwrap_or(0);
        let mut text = vec![0u16; length + 1];
        let got = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
        let got = text.get(..usize::try_from(got).unwrap_or(0));
        let read = String::from_utf16_lossy(got.unwrap_or(&[]));
        // A secret may have stood there, so nothing of it stays behind in this place.
        text.fill(0);
        read
    }
}

/// How high the inside of a window is.
fn height(window: HWND) -> i32 {
    let mut inside = RECT::default();
    // SAFETY: the call writes one `RECT`.
    unsafe { GetClientRect(window, &mut inside) };
    inside.bottom
}

/// Moves the page under the window.
fn scroll(window: HWND, inner: &Inner, what: Scroll) {
    let top = inner.top.get();
    let new = scrolled(top, height(window), inner.tall.get(), what);
    if new == top {
        return;
    }
    inner.top.set(new);
    // SAFETY: without places and without somewhere to write to, all of the window moves, its
    // controls with it.
    unsafe {
        let how = SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE;
        ScrollWindowEx(
            window,
            0,
            top - new,
            null(),
            null(),
            null_mut(),
            null_mut(),
            how,
        );
    }
    show_bar(window, inner);
}

/// Shows the scroll bar as the page stands. Where everything is seen there is none to use.
fn show_bar(window: HWND, inner: &Inner) {
    let info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
        nMin: 0,
        nMax: (inner.tall.get() - 1).max(0),
        nPage: u32::try_from(height(window)).unwrap_or(0).max(1),
        nPos: inner.top.get(),
        nTrackPos: 0,
    };
    // SAFETY: `info` is a whole `SCROLLINFO` that says its size.
    unsafe { SetScrollInfo(window, SB_VERT, &info, 1) };
}

/// The function that Windows calls for a part of a window.
unsafe extern "system" fn hear(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: with this message Windows gives the request that the window is made with.
        unsafe {
            let request = second as *const CREATESTRUCTW;
            SetWindowLongPtrW(window, GWLP_USERDATA, (*request).lpCreateParams as isize);
        }
    }
    // SAFETY: the pointer is null, or the one that `Sheet::new` gave, which is good for as long
    // as the window. Only single values in it are read and set.
    let inner = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inner).as_ref() };
    if let Some(inner) = inner {
        // SAFETY: the numbers are those that Windows gave with this message.
        if let Some(answer) = unsafe { heard(window, inner, message, first, second) } {
            return answer;
        }
    }
    // SAFETY: what this function does not answer, Windows does, with the same numbers.
    unsafe { DefWindowProcW(window, message, first, second) }
}

/// The answer to a message, when it is one that is answered here.
///
/// # Safety
///
/// `first` and `second` came with this message from Windows.
unsafe fn heard(
    window: HWND,
    inner: &Inner,
    message: u32,
    first: WPARAM,
    second: LPARAM,
) -> Option<LRESULT> {
    let high = (first >> 16) as u16;
    match message {
        WM_COMMAND if second != 0 => {
            let id = first as u16;
            let done = match u32::from(high) {
                BN_CLICKED => Done::Pressed(id),
                EN_CHANGE => Done::Typed(id),
                _ => return Some(0),
            };
            if !inner.quiet.get() {
                inner.heard.borrow_mut().push_back(done);
            }
            Some(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT => {
            let control = second as HWND;
            let paint = inner.paint.borrow().clone();
            // SAFETY: with these messages Windows gives the picture to draw on and the
            // control. The number was put there by `colours_of`. The brush lives as long as
            // the colours of this part.
            unsafe {
                let (ink, ground) = colours_from(GetWindowLongPtrW(control, GWLP_USERDATA));
                let picture = first as HDC;
                SetTextColor(picture, paint.ink(ink));
                SetBkColor(picture, paint.ground(ground));
                Some(paint.brush(ground) as LRESULT)
            }
        }
        WM_ERASEBKGND => {
            let mut inside = RECT::default();
            let paint = inner.paint.borrow().clone();
            // SAFETY: with this message Windows gives the picture to draw on.
            unsafe {
                GetClientRect(window, &mut inside);
                FillRect(first as HDC, &inside, paint.brush(inner.ground));
            }
            Some(1)
        }
        WM_VSCROLL if second == 0 => {
            let line = inner.line.get();
            let page = (height(window) - line).max(1);
            let what = match i32::from(first as u16) {
                SB_LINEUP => Scroll::By(-line),
                SB_LINEDOWN => Scroll::By(line),
                SB_PAGEUP => Scroll::By(-page),
                SB_PAGEDOWN => Scroll::By(page),
                SB_TOP => Scroll::To(0),
                SB_BOTTOM => Scroll::To(i32::MAX),
                SB_THUMBTRACK => Scroll::To(thumb(window)),
                _ => return Some(0),
            };
            scroll(window, inner, what);
            Some(0)
        }
        WM_MOUSEWHEEL => {
            // A notch of the wheel is 120, and moves three lines.
            let turned = inner.wheel.get() + i32::from(high as i16);
            let rows = turned * 3 * inner.line.get() / 120;
            inner.wheel.set(if rows == 0 { turned } else { 0 });
            scroll(window, inner, Scroll::By(-rows));
            Some(0)
        }
        _ => None,
    }
}

/// Where the person holds the scroll bar.
fn thumb(window: HWND) -> i32 {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_TRACKPOS,
        ..SCROLLINFO::default()
    };
    // SAFETY: `info` is a whole `SCROLLINFO` that says its size and what is asked for.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetScrollInfo(window, SB_VERT, &mut info)
    };
    info.nTrackPos
}

/// The control after or before this one in the order of the Tab key.
pub(crate) fn next_in_order(window: HWND, from: HWND, back: bool) -> HWND {
    // SAFETY: the call takes two windows and a number.
    unsafe { GetNextDlgTabItem(window, from, i32::from(back)) }
}
