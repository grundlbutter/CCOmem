//! The window of the notice.
//!
//! It is made of Windows' own controls, so the keyboard, a screen reader and a contrast theme
//! work in it as everywhere. Nothing in it answers for the person: no timer runs, and whatever
//! ends it but the button that agrees is a cancel.

use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::OnceLock;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetMessageW, GetWindowLongPtrW,
    GetWindowRect, LoadCursorW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, CS_DBLCLKS, DM_GETDEFID,
    GWLP_USERDATA, IDC_ARROW, MSG, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNORMAL, WA_INACTIVE,
    WM_ACTIVATE, WM_CLOSE, WM_DPICHANGED, WM_NCCREATE, WM_SETFOCUS, WM_SETTINGCHANGE,
    WM_SYSCOLORCHANGE, WM_THEMECHANGED, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_EX_APPWINDOW,
    WS_EX_CONTROLPARENT, WS_POPUP, WS_SYSMENU,
};

use crate::face::{scale_at, Fonts, Scale, Size, MESSAGE_TEXT};
use crate::layout::{wide, Layout, Pressed, AGREE, CANCEL};
use crate::main_window::now;
use crate::notice_places::{places, Places, BOX};
use crate::paint::Paint;
use crate::place::{Ground, Place, Scroll};
use crate::sheet::{next_in_order, this_program, Done, Heard, Sheet, GUARD};
use crate::top::{
    bar_width, dpi_of, focus_in, frame, give_focus, in_the_middle, key_of, pass_on, screen_of,
    what_key_does, Came, Key,
};
use crate::tray::Icons;
use crate::version6::Version6;
use crate::UiError;

const STYLE: u32 = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
const MORE: u32 = WS_EX_CONTROLPARENT;

/// The high half of the answer to `DM_GETDEFID`: there is a button that Enter presses.
const HAS_MAIN_BUTTON: isize = 0x534b;

/// The scale and the screen of a window that nobody sees: for tests and for pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pretend {
    pub(crate) scale: Scale,
    /// The part of the screen that the window may fill.
    pub(crate) work: Place,
}

/// What the function of the window needs. Windows calls it again while it is at work, so the
/// body is only taken when nobody else has it.
struct Inner {
    closed: Cell<bool>,
    /// The control that had the keyboard when another window came to the front.
    focus: Cell<HWND>,
    main: Cell<u16>,
    pretend: Option<Pretend>,
    body: RefCell<Option<Body>>,
}

/// What stands in the window.
struct Body {
    layout: Layout,
    page: Sheet,
    below: Sheet,
    places: Places,
    icons: Icons,
}

/// The window, as long as it is there.
pub(crate) struct NoticeWindow {
    window: HWND,
    inner: Rc<Inner>,
    heard: Heard,
    /// Since when it stands there.
    since: Cell<u64>,
    /// It goes last: the controls belong to version 6 until they are gone.
    _version_6: Option<Version6>,
}

fn class() -> *const u16 {
    static MADE: OnceLock<u16> = OnceLock::new();
    let name = w!("CCOmem.Notice");
    MADE.get_or_init(|| {
        // SAFETY: the cursor is one of Windows' own. The class is a whole `WNDCLASSEXW` that
        // says its size, and its function has the signature of one.
        unsafe {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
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

/// What went wrong last in this thread, as Windows counts it.
pub(crate) fn last_error() -> UiError {
    // SAFETY: the call takes nothing.
    let code = unsafe { GetLastError() };
    UiError::Windows { code }
}

/// Shows the notice and waits until the person has ended it. While it is open, `owner` takes no
/// click and no key. It is a window of this thread, or null for none.
pub(crate) fn show(layout: &Layout, owner: HWND) -> Result<Pressed, UiError> {
    let notice = NoticeWindow::new(layout, owner, None)?;
    // SAFETY: the calls take windows and numbers.
    unsafe {
        EnableWindow(owner, 0);
        ShowWindow(notice.window, SW_SHOWNORMAL);
        SetForegroundWindow(notice.window);
    }
    notice.focus_main();
    let pressed = notice.wait();
    // The owner takes clicks again before the window goes. Otherwise Windows would bring the
    // window of another program to the front.
    //
    // SAFETY: as above.
    unsafe { EnableWindow(owner, 1) };
    Ok(pressed)
}

impl NoticeWindow {
    /// Makes the window with everything in it, and does not show it.
    pub(crate) fn new(
        layout: &Layout,
        owner: HWND,
        pretend: Option<Pretend>,
    ) -> Result<NoticeWindow, UiError> {
        let version_6 = Version6::activate();
        let inner = Rc::new(Inner {
            closed: Cell::new(false),
            focus: Cell::new(null_mut()),
            main: Cell::new(u16::try_from(layout.default_button).unwrap_or(0)),
            pretend,
            body: RefCell::new(None),
        });
        let screen = screen_of(owner);
        let more = MORE | if owner.is_null() { WS_EX_APPWINDOW } else { 0 };
        // SAFETY: the class was registered, and the title ends with a zero and lives until the
        // call returns. The window gets a pointer to `inner`, which outlives it: see `drop`.
        let window = unsafe {
            CreateWindowExW(
                more,
                class(),
                wide(&layout.title).as_ptr(),
                STYLE,
                screen.work.x,
                screen.work.y,
                0,
                0,
                owner,
                null_mut(),
                this_program(),
                Rc::as_ptr(&inner).cast(),
            )
        };
        if window.is_null() {
            return Err(last_error());
        }
        let notice = NoticeWindow {
            window,
            inner,
            heard: Heard::default(),
            since: Cell::new(now()),
            _version_6: version_6,
        };
        let (scale, work) = match pretend {
            Some(pretend) => (pretend.scale, pretend.work),
            None => (scale_at(screen.dpi), screen.work),
        };
        let fonts = Rc::new(Fonts::new(scale, MESSAGE_TEXT));
        let paint = Rc::new(Paint::now());
        let sheet = |ground| {
            let (fonts, paint) = (Rc::clone(&fonts), Rc::clone(&paint));
            Sheet::new(window, ground, Rc::clone(&notice.heard), fonts, paint)
                .ok_or_else(last_error)
        };
        let mut body = Body {
            layout: layout.clone(),
            page: sheet(Ground::Page)?,
            below: sheet(Ground::Edge)?,
            places: Places {
                size: Size { w: 0, h: 0 },
                page: Vec::new(),
                tall: 0,
                below: Vec::new(),
                below_tall: 0,
            },
            icons: Icons::default(),
        };
        body.stand(window, &fonts, scale, work, None);
        *notice.inner.body.borrow_mut() = Some(body);
        Ok(notice)
    }

    /// The window itself.
    pub(crate) fn window(&self) -> HWND {
        self.window
    }

    /// Gives the keyboard to the button that Enter presses.
    pub(crate) fn focus_main(&self) {
        let main = self.inner.main.get();
        self.with(|body| body.below.focus(main));
    }

    fn with<T>(&self, work: impl FnOnce(&Body) -> T) -> Option<T> {
        self.inner.body.borrow().as_ref().map(work)
    }

    /// Waits until the person has ended the window.
    fn wait(&self) -> Pressed {
        loop {
            if let Some(pressed) = self.ended() {
                return pressed;
            }
            let mut message = MSG::default();
            // SAFETY: the call writes one `MSG`. It is asked for every message of this thread.
            let got = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            if got <= 0 {
                // The whole program is to end. The loop around this one hears it as well.
                //
                // SAFETY: the call takes a number.
                unsafe { PostQuitMessage(message.wParam as i32) };
                self.inner.closed.set(true);
                continue;
            }
            self.take(&message);
        }
    }

    /// Does what one message asks for.
    pub(crate) fn take(&self, message: &MSG) {
        let before = focus_in(self.window);
        match key_of(self.window, message) {
            Some(came) if self.key(came) => {}
            _ => pass_on(self.window, message),
        }
        let now = focus_in(self.window);
        if now != before {
            self.with(|body| body.page.bring_into_sight(now));
        }
    }

    /// Does what a key does here. `false` leaves it to Windows.
    fn key(&self, came: Came) -> bool {
        let focus = focus_in(self.window);
        let placed = self
            .with(|body| {
                let found = body.page.placed_of(focus).or(body.below.placed_of(focus));
                found.cloned()
            })
            .flatten();
        match what_key_does(came, placed.as_ref(), Some(self.inner.main.get())) {
            Key::Press(id) => self.heard.borrow_mut().push_back(Done::Pressed(id)),
            Key::Leave => self.inner.closed.set(true),
            Key::Page { down } => {
                self.with(|body| body.page.scroll_page(down));
            }
            Key::End { last } => {
                let row = if last { i32::MAX } else { 0 };
                self.with(|body| body.page.scroll(Scroll::To(row)));
            }
            Key::Next { back } => {
                give_focus(self.window, next_in_order(self.window, focus, back));
            }
            Key::Nothing => {}
            Key::Windows => return false,
        }
        true
    }

    /// How the person ended the window, when they did. The box counts as it stands now.
    fn ended(&self) -> Option<Pressed> {
        let box_ticked = self.with(Body::ticked).unwrap_or(false);
        if self.inner.closed.get() {
            return Some(Pressed {
                button: CANCEL,
                box_ticked,
            });
        }
        while let Some(done) = self.next_done() {
            let pressed = match done {
                Done::Pressed(id) if id != BOX => i32::from(id),
                _ => continue,
            };
            // The yes on which everything else stands takes nothing in the first second: the
            // second click of a double click on what opened this window would be one.
            if pressed == AGREE && now().saturating_sub(self.since.get()) < GUARD {
                continue;
            }
            return Some(Pressed {
                button: pressed,
                box_ticked,
            });
        }
        None
    }

    fn next_done(&self) -> Option<Done> {
        self.heard.borrow_mut().pop_front()
    }
}

impl Drop for NoticeWindow {
    fn drop(&mut self) {
        // The parts go before the window that they stand in.
        let body = self.inner.body.borrow_mut().take();
        drop(body);
        // SAFETY: the window is this value's own. Afterwards nothing holds the pointer to
        // `inner`, and version 6 is let go after the last control.
        unsafe { DestroyWindow(self.window) };
    }
}

impl Body {
    fn ticked(&self) -> bool {
        self.page.ticked(BOX) || self.below.ticked(BOX)
    }

    /// Puts everything to its place at this scale, in the middle of `work` or at `at`.
    fn stand(
        &mut self,
        window: HWND,
        fonts: &Rc<Fonts>,
        scale: Scale,
        work: Place,
        at: Option<(i32, i32)>,
    ) {
        let edge = frame(STYLE, MORE, dpi_of(window));
        let room = Size {
            w: (work.w - edge.w).max(1),
            h: (work.h - edge.h).max(1),
        };
        let measure = |text: &str, face, width| fonts.measure(text, face, width);
        let bar = bar_width(scale.dpi);
        self.icons = Icons::of(window, scale.dpi);
        self.places = places(&self.layout, &measure, scale, room, bar);
        let Size { w, h } = self.places.size;
        let mut place = in_the_middle(
            work,
            Size {
                w: w + edge.w,
                h: h + edge.h,
            },
        );
        if let Some((x, y)) = at {
            (place.x, place.y) = (x, y);
        }
        let Place { x, y, .. } = place;
        // SAFETY: the window is the one of this body. No pointer is passed.
        unsafe {
            let how = SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(window, null_mut(), x, y, place.w, place.h, how);
        }
        let mut inside = RECT::default();
        // SAFETY: the call writes one `RECT`.
        unsafe { GetClientRect(window, &mut inside) };
        let below_tall = self.places.below_tall;
        let page_h = (inside.bottom - below_tall).max(0);
        self.page.set_fonts(Rc::clone(fonts));
        self.below.set_fonts(Rc::clone(fonts));
        self.page.stand(0, 0, inside.right, page_h);
        self.below.stand(0, page_h, inside.right, below_tall);
        let (page, below) = (self.places.page.clone(), self.places.below.clone());
        self.page.show(page, self.places.tall, 0);
        self.below.show(below, below_tall, 0);
    }

    /// Draws everything anew for other colours, another size of text or another scaling.
    fn anew(&mut self, window: HWND, pretend: Option<Pretend>, at: Option<(i32, i32)>, dpi: u32) {
        let focus = [&self.page, &self.below].map(Sheet::focused);
        self.layout.box_ticked = self.ticked();
        let (scale, work) = match pretend {
            Some(pretend) => (
                Scale {
                    dpi,
                    ..pretend.scale
                },
                pretend.work,
            ),
            None => (scale_at(dpi), screen_of(window).work),
        };
        let paint = Rc::new(Paint::now());
        self.page.set_paint(Rc::clone(&paint));
        self.below.set_paint(paint);
        // Without a place of Windows' choice the window stays where it is.
        let mut now = RECT::default();
        // SAFETY: the call writes one `RECT`.
        unsafe { GetWindowRect(window, &mut now) };
        let at = at.unwrap_or((now.left, now.top));
        let fonts = Rc::new(Fonts::new(scale, MESSAGE_TEXT));
        self.stand(window, &fonts, scale, work, Some(at));
        // The box may have moved from one part to the other, and the keyboard goes with it.
        for id in focus.into_iter().flatten() {
            self.page.focus(id);
            self.below.focus(id);
        }
    }
}

/// The function that Windows calls for the window.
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
    // SAFETY: the pointer is null, or the one that `NoticeWindow::new` gave, which is good for
    // as long as the window.
    let inner = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inner).as_ref() };
    if let Some(inner) = inner {
        let anew = |at, dpi| {
            if let Ok(mut body) = inner.body.try_borrow_mut() {
                if let Some(body) = body.as_mut() {
                    body.anew(window, inner.pretend, at, dpi);
                }
            }
        };
        match message {
            WM_CLOSE => {
                inner.closed.set(true);
                return 0;
            }
            DM_GETDEFID => return HAS_MAIN_BUTTON << 16 | inner.main.get() as isize,
            WM_ACTIVATE if first as u32 & 0xffff == WA_INACTIVE => {
                inner.focus.set(focus_in(window));
            }
            WM_SETFOCUS if give_focus(window, inner.focus.get()) => return 0,
            WM_DPICHANGED => {
                // SAFETY: with this message Windows gives the place that it proposes.
                let place = unsafe { *(second as *const RECT) };
                anew(Some((place.left, place.top)), first as u32 & 0xffff);
                return 0;
            }
            WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED => {
                let dpi = inner
                    .pretend
                    .map_or_else(|| dpi_of(window), |one| one.scale.dpi);
                anew(None, dpi);
            }
            _ => {}
        }
    }
    // SAFETY: what this function does not answer, Windows does, with the same numbers.
    unsafe { DefWindowProcW(window, message, first, second) }
}

#[cfg(test)]
mod tests {
    use ccomem_notice::notice;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{GetObjectW, LOGFONTW};
    use windows_sys::Win32::UI::Controls::BCM_GETIDEALSIZE;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        IsWindowEnabled, VK_ESCAPE, VK_NEXT, VK_RETURN, VK_SPACE, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, IsWindow, IsWindowVisible, PostMessageW, SendMessageW, BM_CLICK, WM_CLOSE,
        WM_DPICHANGED, WM_GETFONT, WM_KEYDOWN, WM_KEYUP, WS_VISIBLE,
    };

    use super::*;
    use crate::desk::{helper, on_a_desk};
    use crate::face::Face;
    use crate::layout::{layout, Before};
    use crate::place::{Kind, Placed};
    use crate::sheet::text_of;

    const NEW: Before = Before::New { ticked_once: true };

    fn words(before: Before) -> Layout {
        let notice = notice("cco.ccoverwatch.com").expect("a good name for a site");
        layout(&notice, before).expect("a notice the window can show")
    }

    fn pretend(dpi: u32, w: i32, h: i32) -> Pretend {
        Pretend {
            scale: Scale { dpi, text: 100 },
            work: Place { x: 0, y: 0, w, h },
        }
    }

    /// The window as `show` has it, on a desktop that nobody sees. It stands there for long.
    fn open(before: Before, pretend: Option<Pretend>) -> NoticeWindow {
        let notice = NoticeWindow::new(&words(before), null_mut(), pretend).expect("a window");
        notice.since.set(0);
        // SAFETY: the call takes a window and a number.
        unsafe { ShowWindow(notice.window, SW_SHOWNORMAL) };
        notice.focus_main();
        notice
    }

    fn controls(notice: &NoticeWindow) -> Vec<(Placed, HWND)> {
        notice
            .with(|body| [body.page.all(), body.below.all()].concat())
            .expect("the window has a body")
    }

    /// Puts a key into the queue of the thread, as if it were pressed at the control that has
    /// the keyboard, and lets the window take all that is in the queue.
    fn press(notice: &NoticeWindow, key: u16) {
        // SAFETY: the calls take windows and numbers.
        unsafe {
            PostMessageW(focus_in(notice.window), WM_KEYDOWN, usize::from(key), 1);
            PostMessageW(
                focus_in(notice.window),
                WM_KEYUP,
                usize::from(key),
                0xc000_0001,
            );
        }
        take_all(notice);
    }

    fn take_all(notice: &NoticeWindow) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, PM_REMOVE};
        let mut message = MSG::default();
        // SAFETY: the call writes one `MSG`.
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            notice.take(&message);
        }
    }

    fn focused(notice: &NoticeWindow) -> Option<u16> {
        notice
            .with(|body| body.page.focused().or(body.below.focused()))
            .flatten()
    }

    fn rect(window: HWND) -> RECT {
        let mut place = RECT::default();
        // SAFETY: the call writes one `RECT`.
        unsafe { GetWindowRect(window, &mut place) };
        place
    }

    /// This test program has no manifest, as the setup program has none that names version 6.
    /// The controls are those of version 6 all the same: only they tell how large they want
    /// to be.
    #[test]
    fn the_controls_are_those_of_version_6() {
        on_a_desk(|| {
            let notice = open(NEW, None);

            for (placed, window) in controls(&notice) {
                if placed.kind == Kind::Text {
                    continue;
                }
                let mut size = [0i32; 2];
                // SAFETY: with this message a button writes one `SIZE`, which is two numbers.
                let told = unsafe {
                    SendMessageW(window, BCM_GETIDEALSIZE, 0, size.as_mut_ptr() as isize)
                };
                assert_eq!(told, 1, "{:?}", placed.text);
                assert!(size[0] > 0 && size[1] > 0);
            }
        });
    }

    /// Every text of the notice can be read from the window, word for word, each from a
    /// control of Windows that programs for the blind can read: plain texts, and buttons with
    /// exactly their names.
    #[test]
    fn every_text_is_read_back() {
        on_a_desk(|| {
            let before = [
                Before::New { ticked_once: false },
                NEW,
                Before::Agreed { share_now: true },
            ];
            for before in before {
                let layout = words(before);
                let notice = open(before, None);
                let mut expected = vec![
                    ("Static", layout.main_line.clone()),
                    ("Static", layout.box_title.clone()),
                    ("Button", layout.box_words.clone()),
                    ("Static", layout.footer.clone()),
                    ("Button", "I agree".to_string()),
                    ("Button", "Cancel".to_string()),
                ];
                expected.extend(
                    layout
                        .paragraphs
                        .iter()
                        .map(|one| ("Static", one.text.clone())),
                );
                expected.extend(layout.below_box.iter().map(|text| ("Static", text.clone())));

                let mut read: Vec<(String, String)> = Vec::new();
                for (_, window) in controls(&notice) {
                    // SAFETY: the calls take a window, and one writes at most 32 units.
                    unsafe {
                        assert_ne!(IsWindowVisible(window), 0);
                        let mut class = [0u16; 32];
                        let length = GetClassNameW(window, class.as_mut_ptr(), 32) as usize;
                        let text = text_of(window);
                        if !text.is_empty() {
                            read.push((String::from_utf16_lossy(&class[..length]), text));
                        }
                    }
                }

                assert_eq!(text_of(notice.window), "CCOmem: your data and your choices");
                assert_eq!(read.len(), expected.len());
                for (class, text) in expected {
                    assert!(
                        read.contains(&(class.to_string(), text.clone())),
                        "{class} {text:?}"
                    );
                }
            }
        });
    }

    /// The title of the choice is drawn with bold letters, and a paragraph is not.
    #[test]
    fn the_title_of_the_box_is_bold() {
        on_a_desk(|| {
            let notice = open(NEW, None);
            let weight = |text: &str| {
                let all = controls(&notice);
                let (_, window) = all
                    .iter()
                    .find(|(placed, _)| placed.text.starts_with(text))
                    .expect("the text is there");
                let mut letters = LOGFONTW::default();
                // SAFETY: the control tells its letters, and the call writes one `LOGFONTW`.
                unsafe {
                    let font = SendMessageW(*window, WM_GETFONT, 0, 0) as HWND;
                    let size = size_of::<LOGFONTW>() as i32;
                    assert_eq!(GetObjectW(font, size, (&raw mut letters).cast()), size);
                }
                letters.lfWeight
            };

            assert!(weight("Contribute to Known Players") >= 700);
            assert!(weight("Before this PC sends anything") >= 700);
            assert!(weight("What this program reads") < 600);
            assert!(weight("Also share what my characters see") < 600);
        });
    }

    /// At 100, 150 and 225 percent, on a large screen and on one of 1366 by 768 with a task
    /// bar: the window fits on the screen, each control has the room that its text needs, both
    /// buttons are wholly seen, and the last line of the text can be scrolled to.
    #[test]
    fn it_fits_or_scrolls_on_every_screen() {
        on_a_desk(|| {
            for (w, h) in [(1366, 728), (1920, 1040), (3440, 1400)] {
                for dpi in [96, 144, 216] {
                    let on = pretend(dpi, w, h);
                    let notice = open(NEW, Some(on));
                    let name = format!("{dpi} on {w} by {h}");

                    let outside = rect(notice.window);
                    assert!(outside.left >= 0 && outside.top >= 0, "{name}");
                    assert!(outside.right <= w && outside.bottom <= h, "{name}");
                    let fonts = Fonts::new(on.scale, MESSAGE_TEXT);
                    for (placed, window) in controls(&notice) {
                        let place = rect(window);
                        let (have_w, have_h) = (place.right - place.left, place.bottom - place.top);
                        let side = match placed.kind {
                            Kind::Text => 0,
                            _ => on.scale.px(17),
                        };
                        if !placed.text.is_empty() {
                            let need = fonts.measure(&placed.text, placed.face, have_w - side);
                            assert!(need.h <= have_h, "{name}: {:?}", placed.text);
                            assert!(need.w <= have_w, "{name}: {:?}", placed.text);
                        }
                        if matches!(placed.kind, Kind::Button { .. }) {
                            assert!(place.bottom <= outside.bottom, "{name}");
                            assert!(place.right <= outside.right, "{name}");
                        }
                    }

                    notice.with(|body| body.page.scroll(Scroll::To(i32::MAX)));
                    let (top, tall) = notice.with(|body| body.page.scrolled_to()).expect("a body");
                    let page = notice.with(|body| body.page.window()).expect("a body");
                    let seen = rect(page).bottom - rect(page).top;
                    assert_eq!(top, (tall - seen).max(0), "{name}");
                    // At 100 percent nothing has to be scrolled, also on the small screen.
                    if dpi == 96 {
                        assert_eq!(top, 0, "{name}");
                    }
                }
            }
        });
    }

    /// Tab goes from Cancel, where the keyboard is at first, to the box, to "I agree" and back
    /// to Cancel, also where the box stands in the part that scrolls.
    #[test]
    fn tab_goes_through_all_three() {
        on_a_desk(|| {
            for on in [None, Some(pretend(216, 1366, 728))] {
                let notice = open(NEW, on);
                let mut order = vec![focused(&notice)];
                for _ in 0..3 {
                    press(&notice, VK_TAB);
                    order.push(focused(&notice));
                }

                assert_eq!(order, [Some(2), Some(BOX), Some(100), Some(2)]);
                assert_eq!(notice.ended(), None);
            }
        });
    }

    /// On a small screen the keyboard alone reaches every line, and the box comes into sight
    /// when the keyboard comes to it.
    #[test]
    fn the_keyboard_reaches_every_line() {
        on_a_desk(|| {
            let notice = open(NEW, Some(pretend(216, 1366, 728)));
            let top = || {
                notice
                    .with(|body| body.page.scrolled_to().0)
                    .expect("a body")
            };
            assert_eq!(top(), 0);

            press(&notice, VK_TAB);
            let page = rect(notice.with(|body| body.page.window()).expect("a body"));
            let window = notice
                .with(|body| body.page.window_of(BOX))
                .flatten()
                .expect("the box stands on the page");
            let tick = rect(window);
            assert!(tick.top >= page.top, "the box begins in sight");
            let whole = tick.bottom <= page.bottom || tick.top == page.top;
            assert!(whole, "as much of the box is seen as there is room for");

            notice.with(|body| body.page.scroll(Scroll::To(0)));
            let mut before = -1;
            while top() > before {
                before = top();
                press(&notice, VK_NEXT);
            }
            let tall = notice
                .with(|body| body.page.scrolled_to().1)
                .expect("a body");
            assert_eq!(top(), tall - (page.bottom - page.top));
        });
    }

    /// Enter, Escape and the X are a cancel, whatever the box is. Enter agrees only at the
    /// button that says so, and a click on it does.
    #[test]
    fn what_ends_it_and_how() {
        on_a_desk(|| {
            let ended = |act: fn(&NoticeWindow)| {
                let notice = open(NEW, None);
                act(&notice);
                take_all(&notice);
                notice
                    .ended()
                    .map(|pressed| (pressed.button, pressed.box_ticked))
            };

            assert_eq!(ended(|_| ()), None);
            assert_eq!(
                ended(|notice| press(notice, VK_RETURN)),
                Some((CANCEL, false))
            );
            assert_eq!(
                ended(|notice| press(notice, VK_ESCAPE)),
                Some((CANCEL, false))
            );
            let close = |notice: &NoticeWindow| {
                // SAFETY: the call takes a window and numbers.
                unsafe { PostMessageW(notice.window, WM_CLOSE, 0, 0) };
            };
            assert_eq!(ended(close), Some((CANCEL, false)));
            let tick_then_enter = |notice: &NoticeWindow| {
                press(notice, VK_TAB);
                press(notice, VK_SPACE);
                press(notice, VK_RETURN);
            };
            assert_eq!(ended(tick_then_enter), Some((CANCEL, true)));
            let tick_then_agree = |notice: &NoticeWindow| {
                press(notice, VK_TAB);
                press(notice, VK_SPACE);
                press(notice, VK_TAB);
                press(notice, VK_RETURN);
            };
            assert_eq!(ended(tick_then_agree), Some((AGREE, true)));
            let click = |notice: &NoticeWindow| {
                let window = notice.with(|body| body.below.window_of(100)).flatten();
                // SAFETY: the call takes a window and numbers.
                unsafe { SendMessageW(window.expect("a button"), BM_CLICK, 0, 0) };
            };
            assert_eq!(ended(click), Some((AGREE, false)));
            // In the first second it may be the second click of a double click. A no counts.
            let click_at_once = |notice: &NoticeWindow| {
                notice.since.set(now());
                let window = notice.with(|body| body.below.window_of(100)).flatten();
                // SAFETY: the call takes a window and numbers.
                unsafe { SendMessageW(window.expect("a button"), BM_CLICK, 0, 0) };
            };
            assert_eq!(ended(click_at_once), None);
            let cancel_at_once = |notice: &NoticeWindow| {
                notice.since.set(now());
                press(notice, VK_RETURN);
            };
            assert_eq!(ended(cancel_at_once), Some((CANCEL, false)));
        });
    }

    /// The box starts ticked only for a person who agreed and ticked it.
    #[test]
    fn the_box_starts_as_the_layout_says() {
        on_a_desk(|| {
            for (before, ticked) in [
                (NEW, false),
                (Before::Agreed { share_now: false }, false),
                (Before::Agreed { share_now: true }, true),
            ] {
                assert_eq!(
                    open(before, None).with(Body::ticked),
                    Some(ticked),
                    "{before:?}"
                );
            }
        });
    }

    /// The window comes to a screen with another scaling: everything grows, the box keeps its
    /// tick and the keyboard stays where it was.
    #[test]
    fn another_scaling_keeps_box_and_keyboard() {
        on_a_desk(|| {
            let notice = open(NEW, Some(pretend(96, 1366, 728)));
            press(&notice, VK_TAB);
            press(&notice, VK_SPACE);
            let before = rect(notice.window);
            let place = RECT {
                left: 30,
                top: 20,
                right: 900,
                bottom: 700,
            };

            // SAFETY: with this message goes a place, which lives until the call returns.
            unsafe {
                let dpi = 216 | 216 << 16;
                SendMessageW(notice.window, WM_DPICHANGED, dpi, &raw const place as isize);
            }

            let after = rect(notice.window);
            assert!(after.right - after.left > before.right - before.left);
            assert_eq!((after.left, after.top), (30, 20));
            assert_eq!(focused(&notice), Some(BOX));
            assert_eq!(notice.with(Body::ticked), Some(true));
            let title = controls(&notice)
                .into_iter()
                .find(|(placed, _)| placed.face == Face::Bold)
                .expect("a bold text");
            assert!(title.0.place.h >= 30);
        });
    }

    /// While the notice is open the window below it takes no click. Afterwards it does again,
    /// and nothing of the notice is left.
    #[test]
    fn the_owner_waits() {
        on_a_desk(|| {
            // SAFETY: a plain window of Windows, which is gone at the end of the test.
            let owner = unsafe {
                CreateWindowExW(
                    0,
                    w!("Static"),
                    null_mut(),
                    WS_CAPTION | WS_VISIBLE,
                    0,
                    0,
                    300,
                    200,
                    null_mut(),
                    null_mut(),
                    this_program(),
                    null_mut(),
                )
            };
            let address = owner.addr();
            let helper = helper(move || {
                let owner: HWND = std::ptr::without_provenance_mut(address);
                let found = || {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, GW_ENABLEDPOPUP};
                    // SAFETY: the call takes a window and a number.
                    unsafe { GetWindow(owner, GW_ENABLEDPOPUP) }
                };
                for _ in 0..400 {
                    let notice = found();
                    if !notice.is_null() && notice != owner {
                        // SAFETY: the calls take windows and numbers.
                        unsafe {
                            let waits = IsWindowEnabled(owner) == 0;
                            PostMessageW(notice, WM_CLOSE, 0, 0);
                            return Some((waits, notice.addr()));
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                None
            });

            let pressed = show(&words(NEW), owner);

            let (waited, notice) = helper.join().expect("it ended").expect("it was found");
            assert!(waited, "the owner took clicks");
            let cancelled = Pressed {
                button: CANCEL,
                box_ticked: false,
            };
            assert_eq!(pressed, Ok(cancelled));
            // SAFETY: the calls take windows.
            unsafe {
                assert_ne!(IsWindowEnabled(owner), 0);
                assert_eq!(IsWindow(std::ptr::without_provenance_mut(notice)), 0);
                DestroyWindow(owner);
            }
        });
    }
}
