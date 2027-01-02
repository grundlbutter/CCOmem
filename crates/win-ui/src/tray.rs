//! The icon beside the clock: its picture, its words, its menu and its messages.
//!
//! Windows keeps the icon for a window and a number. It has no lasting name of its own, because
//! Windows would bind such a name to the place of the program's file.

use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::ptr::null;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{GetLastError, SetLastError, HWND};
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP,
    NIF_TIP, NIIF_NONE, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS,
    NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
    NOTIFYICON_VERSION_4, QUNS_ACCEPTS_NOTIFICATIONS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyIcon, DestroyMenu, FindWindowW,
    GetSystemMetrics, PostMessageW, SendMessageW, SetForegroundWindow, SetMenuDefaultItem,
    TrackPopupMenuEx, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, SM_CXICON, SM_CXSMICON, SM_MENUDROPALIGNMENT, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, WM_CONTEXTMENU, WM_NULL,
    WM_SETICON,
};

use crate::icon_picture::{resource, Picture};
use crate::layout::wide;
use crate::pages::{IconState, MenuRow, Sign};
use crate::top::{dpi_of, screen_of};

/// The number of the one icon of the window.
const NUMBER: u32 = 1;

/// Space or Enter on the icon. `windows-sys` has no name for it.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// From one try to add the icon to the next, in milliseconds.
pub(crate) const TRY_AGAIN: u32 = 2000;

/// How often it is tried: for five minutes. After a sign-in the taskbar can take that long.
const TRIES: u32 = 150;

/// From one look whether Windows shows a message again to the next, in milliseconds.
pub(crate) const OWED_AGAIN: u32 = 5000;

/// What a person did with the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconEvent {
    /// A click with the left button, Space or Enter.
    Open,
    /// The menu is asked for, at this place on the screen.
    Menu {
        /// From the left.
        x: i32,
        /// From the top.
        y: i32,
    },
    /// The message beside the clock was clicked.
    Message,
}

/// What a message of the icon says. `first` and `second` came with it.
pub(crate) fn icon_event(first: usize, second: isize) -> Option<IconEvent> {
    match second as u32 & 0xffff {
        NIN_SELECT | NIN_KEYSELECT => Some(IconEvent::Open),
        WM_CONTEXTMENU => Some(IconEvent::Menu {
            x: i32::from(first as u16 as i16),
            y: i32::from((first >> 16) as u16 as i16),
        }),
        NIN_BALLOONUSERCLICK => Some(IconEvent::Message),
        _ => None,
    }
}

/// The call of Windows for the icon. A test hands in one of its own, so that no icon is ever
/// shown by a test.
pub(crate) type Notify = Box<dyn Fn(u32, &NOTIFYICONDATAW) -> bool>;

/// The call as Windows has it.
pub(crate) fn windows_notify() -> Notify {
    // SAFETY: `data` is a whole `NOTIFYICONDATAW` that says its size, and the call keeps no
    // pointer to it.
    Box::new(|what, data| unsafe { Shell_NotifyIconW(what, data) != 0 })
}

/// Takes the icon of this window away. It needs neither the window nor the thread of it.
pub(crate) fn remove_icon_of(window: HWND, notify: &Notify) {
    let data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: NUMBER,
        ..NOTIFYICONDATAW::default()
    };
    notify(NIM_DELETE, &data);
}

/// Whether Windows shows a message at this moment. It shows none while somebody plays in full
/// screen, and none while the PC is locked. Where Windows does not say it, it is taken to.
fn takes_messages() -> bool {
    #[cfg(test)]
    if let Some(takes) = tests::TAKES.get() {
        return takes;
    }
    let mut state = 0;
    // SAFETY: the call writes one number.
    let asked = unsafe { SHQueryUserNotificationState(&mut state) };
    asked < 0 || state == QUNS_ACCEPTS_NOTIFICATIONS
}

/// The icon beside the clock, or the tries to show one.
pub(crate) struct Tray {
    window: HWND,
    message: u32,
    notify: Notify,
    there: Cell<bool>,
    tries: Cell<u32>,
    state: RefCell<IconState>,
    picture: Cell<Option<Drawn>>,
    /// The title and the text of a message that nobody saw yet.
    owed: RefCell<Option<(String, String)>>,
}

/// A picture that Windows holds for this program.
#[derive(Clone, Copy)]
struct Drawn {
    of: (Picture, u32),
    icon: HICON,
}

impl Tray {
    /// An icon for this window, which hears of it with this message. It is not shown yet.
    pub(crate) fn new(window: HWND, message: u32, state: IconState, notify: Notify) -> Tray {
        Tray {
            window,
            message,
            notify,
            there: Cell::new(false),
            tries: Cell::new(0),
            state: RefCell::new(state),
            picture: Cell::new(None),
            owed: RefCell::new(None),
        }
    }

    /// Shows the icon. `true` says that it has to be tried again after [`TRY_AGAIN`].
    pub(crate) fn add(&self) -> bool {
        if self.there.get() {
            return false;
        }
        let data = self.data(NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP);
        // Where the taskbar answers too late, the icon is there although adding it failed.
        let added = (self.notify)(NIM_ADD, &data) || (self.notify)(NIM_MODIFY, &data);
        if added {
            self.there.set(true);
            self.tries.set(0);
            (self.notify)(NIM_SETVERSION, &data);
            return false;
        }
        self.tries.set(self.tries.get() + 1);
        self.tries.get() < TRIES
    }

    /// Shows the icon again, because the taskbar is a new one. As [`add`](Self::add).
    pub(crate) fn add_to_a_new_taskbar(&self) -> bool {
        self.there.set(false);
        self.tries.set(0);
        self.add()
    }

    /// Shows this picture and these words from now on.
    pub(crate) fn show(&self, state: IconState) {
        if *self.state.borrow() == state {
            return;
        }
        self.state.replace(state);
        self.draw();
    }

    /// Draws the picture anew, in the size that the taskbar wants now.
    pub(crate) fn draw(&self) {
        if self.there.get() {
            let data = self.data(NIF_ICON | NIF_TIP | NIF_SHOWTIP);
            (self.notify)(NIM_MODIFY, &data);
        }
    }

    /// Shows a message beside the clock. Windows holds it back while a person plays in full
    /// screen, and says nothing about it. `true` says that it is owed then, and that
    /// [`give_owed`](Self::give_owed) is to be called after [`OWED_AGAIN`].
    pub(crate) fn message(&self, title: &str, text: &str) -> bool {
        let seen = self.there.get() && takes_messages();
        self.give(title, text);
        self.owed
            .replace((!seen).then(|| (title.to_string(), text.to_string())));
        !seen
    }

    /// Shows the message that is owed, once, as soon as Windows takes one. `true` says that it
    /// is owed still.
    pub(crate) fn give_owed(&self) -> bool {
        if self.owed.borrow().is_none() {
            return false;
        }
        if !self.there.get() || !takes_messages() {
            return true;
        }
        if let Some((title, text)) = self.owed.take() {
            self.give(&title, &text);
        }
        false
    }

    /// What the last message was about is over, so nothing is owed any more.
    pub(crate) fn owe_nothing(&self) {
        self.owed.take();
    }

    fn give(&self, title: &str, text: &str) {
        if self.there.get() {
            let mut data = self.data(NIF_INFO);
            fill(&mut data.szInfoTitle, title);
            fill(&mut data.szInfo, text);
            data.dwInfoFlags = NIIF_NONE | NIIF_RESPECT_QUIET_TIME;
            (self.notify)(NIM_MODIFY, &data);
        }
    }

    /// Shows the menu at this place, and waits until it is closed. Gives the number of what was
    /// chosen.
    pub(crate) fn menu(&self, rows: &[MenuRow], x: i32, y: i32) -> Option<u16> {
        // SAFETY: the menu is made and let go here, each text ends with a zero and is copied,
        // and the calls take the window of this icon. Windows wants the window in front before
        // the menu opens, and a message after it is closed: otherwise the menu stays when a
        // person clicks beside it.
        let chosen = unsafe {
            let menu = CreatePopupMenu();
            for row in rows {
                let (kind, id, words) = menu_row(row);
                AppendMenuW(menu, kind, usize::from(id), wide(&words).as_ptr());
                if let MenuRow::Item { main: true, .. } = row {
                    SetMenuDefaultItem(menu, u32::from(id), 0);
                }
            }
            SetForegroundWindow(self.window);
            let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 {
                TPM_RIGHTALIGN
            } else {
                TPM_LEFTALIGN
            };
            let how = side | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenuEx(menu, how, x, y, self.window, null());
            PostMessageW(self.window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            chosen
        };
        let chosen = u16::try_from(chosen).ok().filter(|id| *id != 0);
        if chosen.is_none() && self.there.get() {
            // The keyboard goes back to the icon, where it came from.
            (self.notify)(NIM_SETFOCUS, &self.data(0));
        }
        chosen
    }

    /// Takes the icon away.
    pub(crate) fn remove(&self) {
        if self.there.replace(false) {
            (self.notify)(NIM_DELETE, &self.data(0));
        }
    }

    /// What Windows is told, with the parts that `flags` names.
    fn data(&self, flags: u32) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: NUMBER,
            uFlags: flags,
            uCallbackMessage: self.message,
            Anonymous: NOTIFYICONDATAW_0 {
                uVersion: NOTIFYICON_VERSION_4,
            },
            ..NOTIFYICONDATAW::default()
        };
        if flags & NIF_ICON != 0 {
            data.hIcon = self.icon();
        }
        fill(&mut data.szTip, &self.state.borrow().tip);
        data
    }

    /// The picture for the state and the taskbar of now.
    fn icon(&self) -> HICON {
        let picture = picture_of(self.state.borrow().sign);
        let dpi = taskbar_dpi();
        // SAFETY: the call takes two numbers.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
        let of = (picture, u32::try_from(size).unwrap_or(16).clamp(16, 256));
        match self.picture.get() {
            Some(drawn) if drawn.of == of => drawn.icon,
            before => {
                let icon = make_icon(of.0, of.1);
                self.picture.set(Some(Drawn { of, icon }));
                // Windows has copied the one before when it was given it.
                if let Some(before) = before {
                    // SAFETY: the icon was made by `make_icon` and is used nowhere else.
                    unsafe { DestroyIcon(before.icon) };
                }
                icon
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        if let Some(drawn) = self.picture.take() {
            // SAFETY: the icon was made by `make_icon` and is used nowhere else.
            unsafe { DestroyIcon(drawn.icon) };
        }
    }
}

/// The picture that says what a sign says.
pub(crate) fn picture_of(sign: Sign) -> Picture {
    match sign {
        Sign::Good => Picture::Sends,
        Sign::Waiting => Picture::Waits,
        Sign::Trouble => Picture::Asks,
        Sign::Nothing => Picture::Nothing,
    }
}

/// Makes an icon of Windows from a picture. It has to be let go with `DestroyIcon`.
pub(crate) fn make_icon(picture: Picture, size: u32) -> HICON {
    let bytes = resource(picture, size);
    let side = size as i32;
    // SAFETY: the bytes are an icon as Windows keeps it in a program's file, and as many as the
    // call is told. Windows copies them. The version is the one that every icon has.
    unsafe {
        CreateIconFromResourceEx(
            bytes.as_ptr(),
            bytes.len() as u32,
            1,
            0x0003_0000,
            side,
            side,
            LR_DEFAULTCOLOR,
        )
    }
}

/// The sign of the program on the bar of a window and in the taskbar.
#[derive(Default)]
pub(crate) struct Icons([HICON; 2]);

impl Icons {
    /// Gives a window the sign, sharp at this scaling. The window shows it as long as this
    /// value is there.
    pub(crate) fn of(window: HWND, dpi: u32) -> Icons {
        let kinds = [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)];
        Icons(kinds.map(|(kind, metric)| {
            // SAFETY: the calls take numbers, a window of this program and an icon.
            unsafe {
                let size = GetSystemMetricsForDpi(metric, dpi);
                let size = u32::try_from(size).unwrap_or(16).clamp(16, 256);
                let icon = make_icon(Picture::Sends, size);
                SendMessageW(window, WM_SETICON, kind as usize, icon.addr() as isize);
                icon
            }
        }))
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        for icon in self.0.into_iter().filter(|icon| !icon.is_null()) {
            // SAFETY: each was made by `make_icon`. Its window is gone or has another one.
            unsafe { DestroyIcon(icon) };
        }
    }
}

/// The scaling of the screen with the taskbar.
fn taskbar_dpi() -> u32 {
    // SAFETY: the name ends with a zero. Where there is no taskbar the call says so, and this
    // program does not ask why.
    unsafe {
        let error = GetLastError();
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), null());
        SetLastError(error);
        if taskbar.is_null() {
            screen_of(taskbar).dpi
        } else {
            dpi_of(taskbar)
        }
    }
}

/// Writes a text into a field of fixed length. What is too long ends with three dots, and never
/// in the middle of a letter.
fn fill(field: &mut [u16], text: &str) {
    field.fill(0);
    let room = field.len().saturating_sub(1);
    let units = |text: &str| text.encode_utf16().count();
    let mut shown = text.replace('\0', "");
    if units(&shown) > room {
        while units(&shown) + 1 > room && shown.pop().is_some() {}
        shown.push('\u{2026}');
    }
    for (place, unit) in field.iter_mut().zip(shown.encode_utf16()) {
        *place = unit;
    }
}

/// A row of the menu as Windows takes it. In a menu one `&` marks a key and a tab begins a
/// second column, and no row means either.
fn menu_row(row: &MenuRow) -> (u32, u16, String) {
    let plain = |words: &str| words.replace('&', "&&").replace('\t', " ");
    match row {
        MenuRow::Item { id, words, .. } => (MF_STRING, *id, plain(words)),
        MenuRow::Words(words) => (MF_STRING | MF_GRAYED, 0, plain(words)),
        MenuRow::Line => (MF_SEPARATOR, 0, String::new()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::ptr::null_mut;
    use std::rc::Rc;

    use windows_sys::Win32::UI::Shell::{
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW,
    };

    use super::*;

    thread_local! {
        /// Whether Windows takes messages, as a test says it.
        pub(crate) static TAKES: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// What Windows was told: the call, the words, the title and the text of a message.
    type Asked = Rc<RefCell<Vec<(u32, String)>>>;

    fn read(field: &[u16]) -> String {
        let end = field.iter().position(|unit| *unit == 0).expect("an end");
        String::from_utf16(&field[..end]).expect("whole letters")
    }

    fn state(sign: Sign, tip: &str) -> IconState {
        IconState {
            sign,
            tip: tip.to_string(),
        }
    }

    /// An icon that is only told to this test. The taskbar takes it from the try `from` on.
    fn told(from: usize) -> (Tray, Asked) {
        let asked = Asked::default();
        let kept = Rc::clone(&asked);
        let notify: Notify = Box::new(move |what, data: &NOTIFYICONDATAW| {
            let words = match read(&{ data.szInfoTitle }) {
                title if title.is_empty() => read(&{ data.szTip }),
                title => format!("{title}: {}", read(&{ data.szInfo })),
            };
            let mut kept = kept.borrow_mut();
            kept.push((what, words));
            let adds = kept.iter().filter(|(what, _)| *what == NIM_ADD).count();
            adds >= from
        });
        let tray = Tray::new(null_mut(), 9, state(Sign::Good, "one"), notify);
        (tray, asked)
    }

    fn calls(asked: &Asked) -> Vec<u32> {
        asked.borrow().iter().map(|(what, _)| *what).collect()
    }

    /// After each time that the icon is added, Windows is told which rules it follows.
    #[test]
    fn it_is_added_again_to_a_new_taskbar() {
        let (tray, asked) = told(0);

        assert!(!tray.add());
        assert!(!tray.add(), "it is there already");
        assert!(!tray.add_to_a_new_taskbar());

        let one = [NIM_ADD, NIM_SETVERSION];
        assert_eq!(calls(&asked), [one, one].concat());
        drop(tray);
        assert_eq!(calls(&asked).last(), Some(&NIM_DELETE));
    }

    /// A program whose window hangs takes its icon away from another thread.
    #[test]
    fn the_icon_goes_without_the_window() {
        let told = Rc::new(Cell::new(None));
        let kept = Rc::clone(&told);
        let notify: Notify = Box::new(move |what, data: &NOTIFYICONDATAW| {
            kept.set(Some((what, data.hWnd, data.uID, data.uFlags)));
            true
        });
        let window = std::ptr::without_provenance_mut(7);
        remove_icon_of(window, &notify);
        assert_eq!(told.get(), Some((NIM_DELETE, window, NUMBER, 0)));
    }

    /// What Windows held back while the person played comes once when they are done, and not when
    /// what it was about is over by then.
    #[test]
    fn a_message_held_back_comes_again() {
        let (tray, asked) = told(0);
        let given = || {
            let all = asked.borrow();
            let said = |(_, words): &&(u32, String)| words == "A title: a text";
            all.iter().filter(said).count()
        };
        TAKES.set(Some(true));
        assert!(tray.message("A title", "a text"), "there is no icon yet");
        assert!(tray.give_owed());
        assert_eq!(given(), 0);
        tray.add();
        assert!(!tray.give_owed());
        assert!(!tray.give_owed());
        assert_eq!(given(), 1);

        assert!(!tray.message("A title", "a text"));
        assert!(!tray.give_owed());
        assert_eq!(given(), 2);

        // Windows is told at once all the same: it may keep it for later itself.
        TAKES.set(Some(false));
        assert!(tray.message("A title", "a text") && tray.give_owed());
        assert_eq!(given(), 3);
        TAKES.set(Some(true));
        assert!(!tray.give_owed());
        assert_eq!(given(), 4);

        TAKES.set(Some(false));
        assert!(tray.message("A title", "a text"));
        tray.owe_nothing();
        TAKES.set(Some(true));
        assert!(!tray.give_owed());
        assert_eq!(given(), 5);
    }

    /// Without a taskbar it is tried for five minutes, and the program goes on without it.
    #[test]
    fn it_is_tried_for_some_minutes() {
        let (late, asked) = told(3);
        assert_eq!([late.add(), late.add(), late.add()], [true, true, false]);
        assert_eq!(calls(&asked).last(), Some(&NIM_SETVERSION));

        let (never, asked) = told(usize::MAX);
        let mut tries = 1;
        while never.add() {
            tries += 1;
        }
        assert_eq!(u64::from(TRY_AGAIN) * tries, 300_000);
        never.show(state(Sign::Trouble, "two"));
        never.message("A title", "A text");
        drop(never);
        let others = |what: &u32| ![NIM_ADD, NIM_MODIFY].contains(what);
        assert!(!calls(&asked).iter().any(others));
    }

    /// Windows is told only what changed.
    #[test]
    fn the_words_and_a_message() {
        let (tray, asked) = told(0);
        tray.add();
        asked.borrow_mut().clear();

        tray.show(state(Sign::Good, "one"));
        tray.show(state(Sign::Trouble, "two & three"));
        tray.message("A title", "A text");

        let expected = ["two & three", "A title: A text"].map(|one| (NIM_MODIFY, one.to_string()));
        assert_eq!(*asked.borrow(), expected);
    }

    #[test]
    fn a_long_text_ends_with_dots() {
        let shown = |text: &str| {
            let mut field = [7u16; 8];
            fill(&mut field, text);
            read(&field)
        };

        assert_eq!(shown("1234567"), "1234567");
        assert_eq!(shown("12345678"), "123456\u{2026}");
        assert_eq!(shown(""), "");
        // The sixth and the seventh unit are one letter, which is not cut in two.
        assert_eq!(shown("12345\u{1f642}89"), "12345\u{2026}");
    }

    #[test]
    fn what_the_icon_tells() {
        let at = |x: i16, y: i16| usize::from(x as u16) | usize::from(y as u16) << 16;
        let menu = Some(IconEvent::Menu { x: -20, y: 700 });
        let number = 1 << 16;

        assert_eq!(icon_event(at(-20, 700), number | 0x7b), menu);
        assert_eq!(icon_event(0, number | 0x400), Some(IconEvent::Open));
        assert_eq!(icon_event(0, number | 0x401), Some(IconEvent::Open));
        assert_eq!(icon_event(0, number | 0x405), Some(IconEvent::Message));
        // The mouse only moved over it, and a button went down or up.
        for other in [0x200, 0x201, 0x202, 0x205, 0x406] {
            assert_eq!(icon_event(0, number | other), None);
        }
    }

    #[test]
    fn words_of_the_menu_mean_nothing_else() {
        let item = MenuRow::Item {
            id: 4,
            words: "This & that\tnow".to_string(),
            main: false,
        };

        assert_eq!(menu_row(&item), (0, 4, "This && that now".to_string()));
        let words = MenuRow::Words("Sending".to_string());
        assert_eq!(menu_row(&words), (1, 0, "Sending".to_string()));
        assert_eq!(menu_row(&MenuRow::Line).0, 0x800);
    }

    /// Windows takes the pictures that are drawn here.
    #[test]
    fn windows_makes_an_icon_of_every_picture() {
        for sign in [Sign::Good, Sign::Waiting, Sign::Trouble, Sign::Nothing] {
            for size in crate::icon_picture::SIZES {
                let icon = make_icon(picture_of(sign), size);
                assert!(!icon.is_null(), "{sign:?} {size}");
                // SAFETY: the icon was just made and is used nowhere.
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}
