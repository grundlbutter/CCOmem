//! The window with pages and the icon beside the clock.
//!
//! Everything of it happens on the thread that called [`run_pages`]. What people do, and what
//! other threads ask for, is only written down while Windows calls this program, and done in
//! the one loop afterwards. So [`Pages`] is never called while it is at work already.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::mem::size_of;
use std::ptr::{null, null_mut, without_provenance_mut};
use std::rc::Rc;
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::Duration;

use ccomem_notice::{Answer, Notice};
use windows_sys::core::{w, BOOL};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{FillRect, MonitorFromWindow, HDC, MONITOR_DEFAULTTONULL};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::Controls::{LVN_ITEMCHANGED, NMHDR, NMLISTVIEW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, EndMenu, EnumThreadWindows, FindWindowExW, FlashWindowEx,
    GetClassNameW, GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, RegisterClassExW,
    RegisterWindowMessageW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WindowFromPoint, CREATESTRUCTW, CS_DBLCLKS, DM_GETDEFID, FLASHWINFO,
    FLASHW_TIMERNOFG, FLASHW_TRAY, GWLP_USERDATA, IDC_ARROW, MINMAXINFO, MSG, MSGFLT_ALLOW,
    SIZE_MINIMIZED, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOWNORMAL, WA_INACTIVE,
    WM_ACTIVATE, WM_CANCELMODE, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_KEYUP, WM_MOUSEWHEEL, WM_NCCREATE, WM_NOTIFY,
    WM_QUERYENDSESSION, WM_SETFOCUS, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_THEMECHANGED,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_EX_CONTROLPARENT, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME,
};

use crate::clipboard;
use crate::dialog::show_over;
use crate::face::{scale_at, Scale, Size};
use crate::layout::{answer, layout, Before};
use crate::message;
use crate::notice_window;
use crate::pages::{Event, Id, MenuRow, Pages, Ui};
use crate::place::{Ground, Scroll};
use crate::sheet::{next_in_order, this_program, Done, Heard};
use crate::table::{self, Told};
use crate::top::{
    dpi_of, focus_in, frame, give_focus, in_the_middle, key_of, pass_on, screen_of, what_key_does,
    Came, Key,
};
use crate::tray::{
    icon_event, remove_icon_of, windows_notify, IconEvent, Notify, Tray, OWED_AGAIN, TRY_AGAIN,
};
use crate::version6::Version6;
use crate::view::{View, FIRST_SIZE, LEAST_SIZE, LIST_ID};
use crate::{can_show_window, Message, MessageAnswer, UiError};

/// The way from any thread to the window of [`run_pages`]. It is the number that Windows gave
/// the window, and no more: it can be copied, and it may outlive the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wake(usize);

impl Wake {
    /// The way to no window, for tests and for a program that runs without one. Nothing happens
    /// when it is used.
    pub const fn nobody() -> Wake {
        Wake(0)
    }

    /// Lets the window hear [`Event::Woken`](crate::Event::Woken) and show what is new. It does
    /// not wait for that.
    pub fn redraw(&self) {
        self.post(messages().redraw);
    }

    /// Takes the icon away and closes the window, also while a question, the notice or the menu
    /// of the icon stands in front of it. It does not wait for that.
    pub fn end(&self) {
        self.post(messages().end);
    }

    /// Takes the icon away at once, from whatever thread this is called: for a program that goes
    /// while the thread of its window hangs. Windows would leave the icon where it is.
    pub fn remove_icon(&self) {
        if self.0 != 0 {
            remove_icon_of(without_provenance_mut(self.0), &windows_notify());
        }
    }

    /// The number of the window, for a question of Windows that is to stand in front of it. 0
    /// where there is none.
    pub fn window(&self) -> usize {
        self.0
    }

    fn post(&self, message: u32) {
        if self.0 != 0 {
            // SAFETY: the call takes a window and numbers. Where the window is gone already it
            // does nothing, and no other window knows a message that was registered.
            unsafe { PostMessageW(without_provenance_mut(self.0), message, 0, 0) };
        }
    }
}

/// What came of [`bring_to_front`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    /// The window of the program that runs already was asked to open and to come to the front.
    Shown,
    /// There is no such window on this desktop.
    NoWindow,
}

/// The messages between threads and programs. Windows gives each name a number of its own, so
/// no other window takes one of them for something else.
struct Messages {
    redraw: u32,
    end: u32,
    open: u32,
    icon: u32,
    taskbar: u32,
}

fn messages() -> &'static Messages {
    static MADE: OnceLock<Messages> = OnceLock::new();
    MADE.get_or_init(|| {
        // SAFETY: each name ends with a zero.
        unsafe {
            Messages {
                redraw: RegisterWindowMessageW(w!("CCOmem.Redraw")),
                end: RegisterWindowMessageW(w!("CCOmem.End")),
                open: RegisterWindowMessageW(w!("CCOmem.Open")),
                icon: RegisterWindowMessageW(w!("CCOmem.Icon")),
                // Windows sends this one to every window when there is a new taskbar.
                taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
            }
        }
    })
}

/// The name of the class of the window, by which a second start finds it.
const CLASS: windows_sys::core::PCWSTR = w!("CCOmem.Window");

/// Opens the window of the program that runs already, for a second start. It hands on its right
/// to come to the front. The first program may still be starting, so for up to three seconds
/// the window is looked for again.
pub fn bring_to_front() -> Front {
    for _ in 0..30 {
        if ask_to_open(CLASS) {
            return Front::Shown;
        }
        sleep(Duration::from_millis(100));
    }
    match ask_to_open(CLASS) {
        true => Front::Shown,
        false => Front::NoWindow,
    }
}

/// Asks each window of this class to open. Gives whether there is one that can be asked.
fn ask_to_open(class: windows_sys::core::PCWSTR) -> bool {
    let mut window: HWND = null_mut();
    let mut asked = false;
    loop {
        // SAFETY: the name of the class ends with a zero, and a title is not asked for. The
        // other calls take a window, a place for one number, and numbers.
        unsafe {
            window = FindWindowExW(null_mut(), window, class, null());
            if window.is_null() {
                return asked;
            }
            let mut program = 0;
            GetWindowThreadProcessId(window, &mut program);
            AllowSetForegroundWindow(program);
            asked |= PostMessageW(window, messages().open, 0, 0) != 0;
        }
    }
}

/// Shows the icon beside the clock and, with `open`, the window, and stays until one of the two
/// ways to end it was used: [`Ui::end`](crate::Ui::end) and [`Wake::end`].
///
/// `make` is called once, when the window is there and before anything is shown of it. It is
/// given the way to the window, which the other threads of the program need, and gives back what
/// the window shows.
///
/// An error means that there was no window. Where only the icon cannot be shown, the window goes
/// on without it.
pub fn run_pages<'a>(
    open: bool,
    make: impl FnOnce(Wake) -> Box<dyn Pages + 'a>,
) -> Result<(), UiError> {
    if !can_show_window() {
        return Err(UiError::NoDesktop);
    }
    let app = App::new(windows_notify(), None)?;
    let mut pages = make(app.wake());
    app.run(open, pages.as_mut());
    Ok(())
}

/// What is to be done in the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Todo {
    /// Open the window: by the icon or by a second start.
    Open,
    Icon(IconEvent),
    Close,
    Woken,
    /// The person chose this page.
    Page(usize),
    /// Ask for everything again.
    Again,
    /// The time of a guarded button may be over.
    Guards,
}

/// The timers of the window.
const SECOND: usize = 1;
const GUARDS: usize = 2;
const ICON: usize = 3;
const END: usize = 4;
const OWED: usize = 5;

/// What the function of the window needs. Windows calls it again while it is at work, so it
/// only sets single values, writes down what is to be done, and takes the view only when
/// nobody else has it.
struct Inner {
    todo: RefCell<VecDeque<Todo>>,
    ending: Cell<bool>,
    /// A question, the notice or the menu stands open.
    nested: Cell<bool>,
    /// The list of the pages is changed by the program itself.
    quiet: Cell<bool>,
    /// The control that had the keyboard when another window came to the front.
    focus: Cell<HWND>,
    /// The button that Enter presses, or 0.
    main: Cell<u16>,
    /// A scale that the window takes instead of the one of its screen, for tests and pictures.
    pretend: Option<Scale>,
    tray: OnceCell<Tray>,
    view: RefCell<Option<View>>,
}

impl Inner {
    fn later(&self, todo: Todo) {
        let mut all = self.todo.borrow_mut();
        // The same twice in a row is once. Another thread may ask faster than can be drawn.
        if all.back() != Some(&todo) {
            all.push_back(todo);
        }
    }

    fn scale(&self, window: HWND) -> Scale {
        self.pretend.unwrap_or_else(|| scale_at(dpi_of(window)))
    }

    /// Does something with the view now, or writes down that everything is to be asked for
    /// again when the view is at work.
    fn with_view(&self, work: impl FnOnce(&mut View)) {
        match self.view.try_borrow_mut() {
            Ok(mut view) => {
                let was = self.quiet.replace(true);
                if let Some(view) = view.as_mut() {
                    work(view);
                }
                self.quiet.set(was);
            }
            Err(_) => self.later(Todo::Again),
        }
    }
}

/// The time in milliseconds since Windows was started.
pub(crate) fn now() -> u64 {
    #[cfg(test)]
    if let Some(time) = tests::TIME.get() {
        return time;
    }
    // SAFETY: the call takes nothing.
    unsafe { GetTickCount64() }
}

const STYLE: u32 =
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN;

fn class() -> windows_sys::core::PCWSTR {
    static MADE: OnceLock<u16> = OnceLock::new();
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
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&class)
        }
    });
    CLASS
}

/// The window, as long as it is there.
pub(crate) struct App {
    window: HWND,
    inner: Rc<Inner>,
    heard: Heard,
    /// Everything is to be asked for again.
    again: Cell<bool>,
    /// The program wants the window open.
    open: Cell<bool>,
    /// The program wants this page.
    go_to: Cell<Option<usize>>,
    /// The window has been on the screen.
    placed: Cell<bool>,
    /// The control that the last key was for, when it was in sight, until all is done that came
    /// of it.
    keyed: Cell<HWND>,
    /// It goes last: the controls belong to version 6 until they are gone.
    _version_6: Option<Version6>,
}

impl App {
    /// Makes the window, and shows nothing of it.
    pub(crate) fn new(notify: Notify, pretend: Option<Scale>) -> Result<App, UiError> {
        let version_6 = Version6::activate();
        let inner = Rc::new(Inner {
            todo: RefCell::default(),
            ending: Cell::new(false),
            nested: Cell::new(false),
            quiet: Cell::new(false),
            focus: Cell::new(null_mut()),
            main: Cell::new(0),
            pretend,
            tray: OnceCell::new(),
            view: RefCell::new(None),
        });
        // SAFETY: the class was registered, and the title ends with a zero. The window gets a
        // pointer to `inner`, which outlives it: see `drop`.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class(),
                w!("CCOmem"),
                STYLE,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                this_program(),
                Rc::as_ptr(&inner).cast(),
            )
        };
        if window.is_null() {
            return Err(notice_window::last_error());
        }
        let app = App {
            window,
            inner,
            heard: Heard::default(),
            again: Cell::new(true),
            open: Cell::new(false),
            go_to: Cell::new(None),
            placed: Cell::new(false),
            keyed: Cell::new(null_mut()),
            _version_6: version_6,
        };
        let view = View::new(window, app.inner.scale(window), Rc::clone(&app.heard))
            .ok_or_else(notice_window::last_error)?;
        app.inner.view.replace(Some(view));
        let tray = Tray::new(window, messages().icon, Default::default(), notify);
        let _ = app.inner.tray.set(tray);
        // A second start has the rights of an ordinary program, also where this one has more.
        for message in [messages().open, messages().taskbar] {
            // SAFETY: the call takes this window and numbers.
            unsafe { ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, null_mut()) };
        }
        Ok(app)
    }

    pub(crate) fn wake(&self) -> Wake {
        Wake(self.window.addr())
    }

    /// Shows the icon and, with `open`, the window, and stays until it is ended.
    pub(crate) fn run(&self, open: bool, pages: &mut dyn Pages) {
        self.open.set(open);
        if let Some(tray) = self.inner.tray.get() {
            tray.show(pages.icon());
            self.icon_tried(tray.add());
        }
        while self.work(pages) {
            let mut message = MSG::default();
            // SAFETY: the call writes one `MSG`. It is asked for every message of this thread.
            if unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } <= 0 {
                return;
            }
            self.take(&message);
        }
    }

    /// Opens the window with this page, without the loop: for tests and pictures.
    pub(crate) fn open_at(&self, which: usize, pages: &mut dyn Pages) {
        self.go_to.set(Some(which));
        self.open.set(true);
        self.work(pages);
    }

    /// The window itself.
    pub(crate) fn window(&self) -> HWND {
        self.window
    }

    /// Goes on trying to show the icon, or stops.
    fn icon_tried(&self, again: bool) {
        // SAFETY: the calls take this window and numbers.
        unsafe {
            if again {
                SetTimer(self.window, ICON, TRY_AGAIN, None);
            } else {
                KillTimer(self.window, ICON);
            }
        }
    }

    /// Gives a message to the control that it is for.
    pub(crate) fn take(&self, message: &MSG) {
        let before = focus_in(self.window);
        // What a key does may come when it goes up again, as with a box.
        if matches!(message.message, WM_KEYDOWN | WM_KEYUP) {
            let seen = |view: &mut View| {
                if view.sheet.in_sight(before) {
                    self.keyed.set(before);
                }
            };
            self.inner.with_view(seen);
        }
        let mut key = false;
        match key_of(self.window, message) {
            Some(came) if self.key(came) => {}
            _ if self.wheel(message) => {}
            came => {
                pass_on(self.window, message);
                key = came.is_some();
            }
        }
        // A key can also lead to another row of the same list.
        let now = focus_in(self.window);
        if key || now != before {
            self.bring_into_sight(now);
        }
    }

    fn bring_into_sight(&self, control: HWND) {
        self.inner
            .with_view(|view| view.sheet.bring_into_sight(control));
    }

    /// Does what a key does here. `false` leaves it to Windows.
    fn key(&self, came: Came) -> bool {
        let focus = focus_in(self.window);
        let main = Some(self.inner.main.get()).filter(|main| *main != 0);
        let mut does = Key::Windows;
        self.inner.with_view(|view| {
            does = what_key_does(came, view.sheet.placed_of(focus), main);
            match does {
                Key::Page { down } => view.sheet.scroll_page(down),
                Key::End { last } => {
                    view.sheet
                        .scroll(Scroll::To(if last { i32::MAX } else { 0 }));
                }
                _ => {}
            }
        });
        match does {
            Key::Windows => return false,
            Key::Press(id) => self.heard.borrow_mut().push_back(Done::Pressed(id)),
            Key::Next { back } => {
                give_focus(self.window, next_in_order(self.window, focus, back));
            }
            // Escape does nothing in this window: who wants it gone closes it.
            Key::Leave | Key::Nothing | Key::Page { .. } | Key::End { .. } => {}
        }
        true
    }

    /// Lets the wheel scroll the page, also while the mouse is over a control that has nothing
    /// to scroll itself.
    fn wheel(&self, message: &MSG) -> bool {
        if message.message != WM_MOUSEWHEEL {
            return false;
        }
        let at = POINT {
            x: i32::from(message.lParam as u16 as i16),
            y: i32::from((message.lParam >> 16) as u16 as i16),
        };
        // SAFETY: the call takes two numbers.
        let under = unsafe { WindowFromPoint(at) };
        let mut page = null_mut();
        self.inner.with_view(|view| {
            if view.sheet.placed_of(under).is_some() && !view.sheet.scrolls_itself(under) {
                page = view.sheet.window();
            }
        });
        if page.is_null() {
            return false;
        }
        let to = MSG {
            hwnd: page,
            ..*message
        };
        // SAFETY: the message came from Windows, and the page is a window of this thread.
        unsafe { DispatchMessageW(&to) };
        true
    }

    /// Whether a guarded button of the page still takes nothing.
    pub(crate) fn guards(&self) -> bool {
        let view = self.inner.view.borrow();
        view.as_ref().is_some_and(|view| view.sheet.guarding())
    }

    /// Does all that is to be done, and shows what came of it. `false` says that the window is
    /// to end.
    pub(crate) fn work(&self, pages: &mut dyn Pages) -> bool {
        loop {
            if self.inner.ending.get() {
                return false;
            }
            if self.open.take() {
                self.open_now(pages);
                continue;
            }
            let todo = self.inner.todo.borrow_mut().pop_front();
            if let Some(todo) = todo {
                self.todo(todo, pages);
                continue;
            }
            let done = self.heard.borrow_mut().pop_front();
            if let Some(done) = done {
                let mut event = None;
                self.inner.with_view(|view| event = view.event(done, now()));
                // A box that a person changed stands as the page says, whatever comes of it.
                self.again.set(true);
                if let Some(event) = event {
                    self.hear(event, pages);
                    self.show(pages);
                }
                continue;
            }
            if self.again.get() {
                self.show(pages);
                continue;
            }
            // What the key did may have moved the page under the person.
            let keyed = self.keyed.replace(null_mut());
            if !keyed.is_null() && keyed == focus_in(self.window) {
                self.bring_into_sight(keyed);
            }
            return true;
        }
    }

    fn todo(&self, todo: Todo, pages: &mut dyn Pages) {
        match todo {
            Todo::Open | Todo::Icon(IconEvent::Open) => self.open.set(true),
            Todo::Icon(IconEvent::Menu { x, y }) => {
                let rows: Vec<MenuRow> = pages.menu();
                let tray = self.inner.tray.get();
                let chosen = self.nested(|_| tray.and_then(|tray| tray.menu(&rows, x, y)));
                if let Some(id) = chosen {
                    self.hear(Event::Menu(id), pages);
                }
            }
            Todo::Icon(IconEvent::Message) => self.hear(Event::MessageClicked, pages),
            Todo::Close => {
                self.inner.with_view(|view| view.forget_secrets());
                // SAFETY: the calls take this window and numbers.
                unsafe {
                    ShowWindow(self.window, SW_HIDE);
                    KillTimer(self.window, SECOND);
                }
                self.hear(Event::Closed, pages);
            }
            Todo::Woken => self.hear(Event::Woken, pages),
            Todo::Page(which) => {
                self.go_to.set(Some(which));
                self.show(pages);
                self.inner.with_view(|view| view.sheet.settle());
                self.hear(Event::Page(which), pages);
            }
            Todo::Again => self.again.set(true),
            Todo::Guards => {
                let mut waiting = false;
                self.inner
                    .with_view(|view| waiting = view.sheet.end_guards(now()));
                if !waiting {
                    // SAFETY: the call takes this window and a number.
                    unsafe { KillTimer(self.window, GUARDS) };
                }
            }
        }
    }

    /// Lets the program do what follows from an event.
    fn hear(&self, event: Event, pages: &mut dyn Pages) {
        pages.heard(event, self);
        self.again.set(true);
    }

    /// Asks the program for everything that is on the screen, and shows what differs.
    fn show(&self, pages: &mut dyn Pages) {
        self.again.set(false);
        if let Some(tray) = self.inner.tray.get() {
            tray.show(pages.icon());
        }
        let names = pages.names();
        let wanted = self.go_to.take();
        self.inner.with_view(|view| {
            let which = wanted.unwrap_or(view.which);
            let which = which.min(names.len().saturating_sub(1));
            view.show(names, which, pages.page(which), now());
            self.inner.main.set(view.main_button().unwrap_or(0));
            if view.sheet.guarding() {
                // SAFETY: the call takes this window and numbers.
                unsafe { SetTimer(self.window, GUARDS, 100, None) };
            }
        });
    }

    /// Opens the window, or brings it to the front.
    fn open_now(&self, pages: &mut dyn Pages) {
        // SAFETY: the calls here take this window and numbers.
        let (was_open, small) = unsafe {
            (
                IsWindowVisible(self.window) != 0,
                IsIconic(self.window) != 0,
            )
        };
        // The screen that it stood on may be gone.
        // SAFETY: the call takes this window and a number.
        let nowhere = unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONULL) }.is_null();
        if !self.placed.replace(true) || (nowhere && !small) {
            self.place();
        }
        self.show(pages);
        if !was_open {
            self.inner.with_view(|view| view.sheet.settle());
        }
        // SAFETY: as above.
        unsafe {
            if small {
                ShowWindow(self.window, SW_RESTORE);
            } else if !was_open {
                // The first call in a program does what the program was started with, which may
                // be to hide, so it is asked a second time.
                ShowWindow(self.window, SW_SHOWNORMAL);
                ShowWindow(self.window, SW_SHOWNORMAL);
            }
            SetForegroundWindow(self.window);
            SetTimer(self.window, SECOND, 1000, None);
        }
        if !was_open {
            self.hear(Event::Opened, pages);
        }
    }

    /// Puts the window into the middle of the screen with the mouse, for the first time.
    fn place(&self) {
        let screen = screen_of(null_mut());
        let at = screen.work;
        let how = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: the calls take this window and numbers.
        unsafe { SetWindowPos(self.window, null_mut(), at.x, at.y, 9, 9, how) };
        // The window is on that screen now and has the scale of it.
        let scale = self.inner.scale(self.window);
        let edge = frame(STYLE, 0, scale.dpi);
        let size = Size {
            w: scale.with_text(FIRST_SIZE.w) + edge.w,
            h: scale.with_text(FIRST_SIZE.h) + edge.h,
        };
        let place = in_the_middle(at, size);
        // SAFETY: as above.
        unsafe {
            SetWindowPos(
                self.window,
                null_mut(),
                place.x,
                place.y,
                place.w,
                place.h,
                how,
            );
        }
        self.inner.with_view(|view| view.renew(scale, now()));
    }

    /// Shows something in front of the window that waits for the person. It is given the window
    /// that it stands in front of, or null while that one is hidden.
    fn nested<T>(&self, work: impl FnOnce(HWND) -> T) -> T {
        // SAFETY: the call takes this window.
        let seen = unsafe { IsWindowVisible(self.window) != 0 };
        let was = self.inner.nested.replace(true);
        let result = work(if seen { self.window } else { null_mut() });
        self.inner.nested.set(was);
        result
    }
}

impl Ui for App {
    fn redraw(&self) {
        self.again.set(true);
    }

    fn show(&self) {
        self.open.set(true);
    }

    fn go_to(&self, page: usize) {
        self.go_to.set(Some(page));
        self.again.set(true);
    }

    fn typed(&self, field: Id) -> String {
        let mut typed = String::new();
        self.inner.with_view(|view| typed = view.typed(field));
        typed
    }

    fn put(&self, field: Id, text: &str) {
        self.inner.with_view(|view| view.put(field, text));
    }

    fn message(&self, title: &str, text: &str) {
        let tray = self.inner.tray.get();
        if tray.is_some_and(|tray| tray.message(title, text)) {
            // SAFETY: the call takes this window and numbers.
            unsafe { SetTimer(self.window, OWED, OWED_AGAIN, None) };
        }
    }

    fn message_over(&self) {
        if let Some(tray) = self.inner.tray.get() {
            tray.owe_nothing();
        }
    }

    fn ask(&self, message: &Message<'_>) -> Result<MessageAnswer, UiError> {
        if self.inner.ending.get() {
            return Ok(MessageAnswer {
                yes: false,
                box_ticked: false,
            });
        }
        let ended = self.nested(|owner| {
            let desktop = self.inner.pretend.is_some() || can_show_window();
            let window = |dialog: &_| show_over(owner, dialog);
            crate::dialog::show_through(desktop, window, &message::dialog(message))
        })?;
        Ok(message::answer(ended))
    }

    fn notice(&self, notice: &Notice, share_now: bool, again: bool) -> Result<Answer, UiError> {
        if self.inner.ending.get() {
            return Ok(Answer {
                agreed: false,
                share: false,
            });
        }
        let before = if again {
            Before::Agreed { share_now }
        } else {
            Before::New { ticked_once: false }
        };
        let layout = layout(notice, before)?;
        self.nested(|owner| notice_window::show(&layout, owner))
            .map(answer)
    }

    fn copy(&self, text: &str) -> bool {
        clipboard::copy(self.window, text)
    }

    fn blink(&self) {
        let how = FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd: self.window,
            dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
            uCount: 0,
            dwTimeout: 0,
        };
        // SAFETY: `how` is a whole `FLASHWINFO` that says its size.
        unsafe { FlashWindowEx(&how) };
    }

    fn end(&self) {
        self.inner.ending.set(true);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // The icon and the parts go before the window that they belong to.
        if let Some(tray) = self.inner.tray.get() {
            tray.remove();
        }
        let view = self.inner.view.borrow_mut().take();
        drop(view);
        // SAFETY: the window is this value's own. Afterwards nothing holds the pointer to
        // `inner`, and version 6 is let go after the last control.
        unsafe { DestroyWindow(self.window) };
    }
}

/// The windows that can stand in front of the main one: a question of Windows and the notice.
fn in_front(window: HWND) -> Vec<HWND> {
    unsafe extern "system" fn one(window: HWND, list: LPARAM) -> BOOL {
        let mut name = [0u16; 32];
        // SAFETY: `list` is the place that `in_front` gave, and the call writes at most as many
        // units as `name` has.
        unsafe {
            let length = GetClassNameW(window, name.as_mut_ptr(), name.len() as i32);
            let name = name.get(..length as usize).unwrap_or_default();
            let name = String::from_utf16_lossy(name);
            if IsWindowVisible(window) != 0 && ["#32770", "CCOmem.Notice"].contains(&name.as_str())
            {
                (*(list as *mut Vec<HWND>)).push(window);
            }
        }
        1
    }
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: `one` is called only while this call runs, and `list` lives until then.
    unsafe {
        let thread = GetWindowThreadProcessId(window, null_mut());
        EnumThreadWindows(thread, Some(one), (&raw mut list) as LPARAM);
    }
    list
}

/// Closes what stands in front of the window, so that the loop around it goes on and ends.
fn close_in_front(window: HWND) {
    // SAFETY: the calls take windows of this thread and numbers.
    unsafe {
        EndMenu();
        SendMessageW(window, WM_CANCELMODE, 0, 0);
        for one in in_front(window) {
            PostMessageW(one, WM_CLOSE, 0, 0);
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
    // SAFETY: the pointer is null, or the one that `App::new` gave, which is good for as long
    // as the window.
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

/// The high half of the answer to `DM_GETDEFID`: there is a button that Enter presses.
const HAS_MAIN_BUTTON: isize = 0x534b;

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
    let own = messages();
    match message {
        _ if message == own.redraw => inner.later(Todo::Woken),
        _ if message == own.end => end(window, inner),
        _ if message == own.open => open(window, inner, Todo::Open),
        _ if message == own.icon => {
            if let Some(event) = icon_event(first, second) {
                open(window, inner, Todo::Icon(event));
            }
        }
        _ if message == own.taskbar => {
            try_icon(window, inner, Tray::add_to_a_new_taskbar);
        }
        WM_TIMER => match first {
            // Nobody sees a window that is made small. It shows all again within a second.
            // SAFETY: the call takes this window.
            SECOND if unsafe { IsIconic(window) } == 0 => inner.later(Todo::Again),
            GUARDS => inner.later(Todo::Guards),
            ICON => try_icon(window, inner, Tray::add),
            END => close_in_front(window),
            OWED => {
                let owed = inner.tray.get().is_some_and(Tray::give_owed);
                if !owed {
                    // SAFETY: the call takes this window and a number.
                    unsafe { KillTimer(window, OWED) };
                }
            }
            _ => return None,
        },
        WM_CLOSE => inner.later(Todo::Close),
        WM_NOTIFY => {
            // SAFETY: with this message Windows gives a place that begins with a `NMHDR`, and
            // with `LVN_ITEMCHANGED` all of it is a `NMLISTVIEW`.
            unsafe {
                let head = second as *const NMHDR;
                let list = (*head).idFrom == usize::from(LIST_ID);
                if list && (*head).code == LVN_ITEMCHANGED && !inner.quiet.get() {
                    if let Some(Told::Selected(row)) = table::told(&*(second as *const NMLISTVIEW))
                    {
                        inner.later(Todo::Page(row));
                    }
                }
            }
            return None;
        }
        DM_GETDEFID => {
            return Some(match inner.main.get() {
                0 => 0,
                main => (HAS_MAIN_BUTTON << 16) | main as isize,
            })
        }
        WM_ACTIVATE => {
            if first as u32 & 0xffff == WA_INACTIVE {
                inner.focus.set(focus_in(window));
            } else {
                inner.with_view(|view| view.sheet.begin_guards(now()));
                // SAFETY: the call takes this window and numbers.
                unsafe { SetTimer(window, GUARDS, 100, None) };
            }
            return None;
        }
        WM_SETFOCUS => {
            give_focus(window, inner.focus.get());
            if focus_in(window).is_null() {
                inner.with_view(|view| {
                    if inner.focus.get().is_null() || !view.sheet.focus_first() {
                        view.focus_list();
                    }
                });
            }
        }
        WM_SIZE if first as u32 != SIZE_MINIMIZED => inner.with_view(|view| view.stand(now())),
        WM_GETMINMAXINFO => {
            let scale = inner.scale(window);
            let edge = frame(STYLE, 0, scale.dpi);
            let work = screen_of(window).work;
            // SAFETY: with this message Windows gives one `MINMAXINFO` to write into.
            unsafe {
                let least = &mut (*(second as *mut MINMAXINFO)).ptMinTrackSize;
                least.x = (scale.with_text(LEAST_SIZE.w) + edge.w).min(work.w);
                least.y = (scale.with_text(LEAST_SIZE.h) + edge.h).min(work.h);
            }
        }
        WM_DPICHANGED => {
            // SAFETY: with this message Windows gives the place that it proposes, and the call
            // takes this window and numbers.
            unsafe {
                let place = *(second as *const RECT);
                let (w, h) = (place.right - place.left, place.bottom - place.top);
                let how = SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, null_mut(), place.left, place.top, w, h, how);
            }
            let scale = inner.scale(window);
            inner.with_view(|view| view.renew(scale, now()));
        }
        WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DISPLAYCHANGE => {
            let scale = inner.scale(window);
            inner.with_view(|view| view.renew(scale, now()));
            if let Some(tray) = inner.tray.get() {
                tray.draw();
            }
            return None;
        }
        WM_ERASEBKGND => {
            let drawn = inner.view.try_borrow().ok().and_then(|view| {
                let view = view.as_ref()?;
                Some((view.paint(), view.line()))
            });
            let (paint, line) = drawn?;
            let mut inside = RECT::default();
            // SAFETY: with this message Windows gives the picture to draw on.
            unsafe {
                let picture = first as HDC;
                GetClientRect(window, &mut inside);
                FillRect(picture, &inside, paint.brush(Ground::Edge));
                let line = RECT {
                    left: line.x,
                    top: line.y,
                    right: line.x + line.w,
                    bottom: line.bottom(),
                };
                FillRect(picture, &line, paint.brush(Ground::Line));
            }
            return Some(1);
        }
        // Windows may end whenever it wants: this program has nothing to ask the person.
        WM_QUERYENDSESSION => return Some(1),
        WM_ENDSESSION if first != 0 => {
            if let Some(tray) = inner.tray.get() {
                tray.remove();
            }
            end(window, inner);
        }
        _ => return None,
    }
    Some(0)
}

/// Writes down that the window is to open, or that the menu is asked for. While something else
/// waits for the person, that comes to the front instead.
fn open(window: HWND, inner: &Inner, todo: Todo) {
    if !inner.nested.get() {
        inner.later(todo);
        return;
    }
    if let Some(front) = in_front(window).first() {
        // SAFETY: the call takes a window.
        unsafe { SetForegroundWindow(*front) };
    }
}

/// Lets the loop end. What stands in front of the window is closed until nothing does.
fn end(window: HWND, inner: &Inner) {
    inner.ending.set(true);
    close_in_front(window);
    // SAFETY: the call takes this window and numbers.
    unsafe { SetTimer(window, END, 100, None) };
}

fn try_icon(window: HWND, inner: &Inner, add: impl FnOnce(&Tray) -> bool) {
    let again = inner.tray.get().is_some_and(add);
    // SAFETY: the calls take this window and numbers.
    unsafe {
        if again {
            SetTimer(window, ICON, TRY_AGAIN, None);
        } else {
            KillTimer(window, ICON);
        }
    }
}

#[cfg(test)]
mod tests;
