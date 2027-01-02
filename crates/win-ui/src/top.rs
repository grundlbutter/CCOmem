//! What the two large windows of this crate, the notice and the main window, have in common:
//! where they stand on the screen, and what the keys do in them.

use std::mem::{size_of, transmute};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetCursorPos, IsChild, IsDialogMessageW, TranslateMessage, MSG, SM_CXVSCROLL,
    WM_CHAR, WM_KEYDOWN,
};

use crate::face::{Size, PLAIN_DPI};
use crate::place::{Kind, Place, Placed};
use crate::version6::{call_in, Call};

/// The part of a screen that a window may fill, and the scaling there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Screen {
    pub(crate) work: Place,
    pub(crate) dpi: u32,
}

/// The screen on which a window stands, or the one with the mouse when there is none.
pub(crate) fn screen_of(window: HWND) -> Screen {
    let mut at = POINT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    type GetDpiForMonitor = unsafe extern "system" fn(HMONITOR, i32, *mut u32, *mut u32) -> i32;
    let (mut dpi, mut same) = (PLAIN_DPI, PLAIN_DPI);
    // SAFETY: each call writes into one value of its kind, and `info` says its size. There is
    // always a nearest screen. The function was looked up under its name, so it has this
    // signature.
    unsafe {
        let screen = if window.is_null() {
            GetCursorPos(&mut at);
            MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)
        };
        GetMonitorInfoW(screen, &mut info);
        // Looked up only now, so that no program needs one more library to start.
        if let Some(found) = call_in("shcore.dll", c"GetDpiForMonitor") {
            let ask = transmute::<Call, GetDpiForMonitor>(found);
            ask(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        }
    }
    let work = info.rcWork;
    Screen {
        work: Place {
            x: work.left,
            y: work.top,
            w: work.right - work.left,
            h: work.bottom - work.top,
        },
        dpi,
    }
}

/// The scaling of a window.
pub(crate) fn dpi_of(window: HWND) -> u32 {
    // SAFETY: the call takes a window.
    match unsafe { GetDpiForWindow(window) } {
        0 => PLAIN_DPI,
        dpi => dpi,
    }
}

/// How wide a scroll bar is at this scaling.
pub(crate) fn bar_width(dpi: u32) -> i32 {
    // SAFETY: the call takes two numbers.
    unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) }
}

/// How much larger a window with these styles is than its inside.
pub(crate) fn frame(style: u32, more: u32, dpi: u32) -> Size {
    let mut place = RECT::default();
    // SAFETY: the call changes one `RECT`.
    unsafe { AdjustWindowRectExForDpi(&mut place, style, 0, more, dpi) };
    Size {
        w: place.right - place.left,
        h: place.bottom - place.top,
    }
}

/// The place of a window of this size in the middle of the screen, and wholly on it.
pub(crate) fn in_the_middle(work: Place, size: Size) -> Place {
    let (w, h) = (size.w.min(work.w), size.h.min(work.h));
    Place {
        x: work.x + (work.w - w) / 2,
        y: work.y + (work.h - h) / 2,
        w,
        h,
    }
}

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// It presses the button with this number.
    Press(u16),
    /// Escape.
    Leave,
    /// It scrolls the page by a window, down or up.
    Page {
        /// Down.
        down: bool,
    },
    /// It scrolls to an end of the page.
    End {
        /// To the last row.
        last: bool,
    },
    /// It goes to the next control, or to the one before.
    Next {
        /// To the one before.
        back: bool,
    },
    /// Nothing at all.
    Nothing,
    /// What Windows does with it.
    Windows,
}

/// A key as it came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Came {
    pub(crate) key: u16,
    /// It is held down, and this is not the first time that it comes.
    pub(crate) again: bool,
    pub(crate) shift: bool,
    pub(crate) control: bool,
}

/// What a key does, when the keyboard is at `focus` and Enter presses `main`.
///
/// Enter presses the button that the keyboard is at, and else the main one. A key that is held
/// down presses nothing: the first press belonged to the window before.
pub(crate) fn what_key_does(came: Came, focus: Option<&Placed>, main: Option<u16>) -> Key {
    let kind = focus.map(|one| one.kind);
    let long = matches!(kind, Some(Kind::Long { .. }));
    let typing = long || matches!(kind, Some(Kind::Field { .. }));
    match came.key {
        VK_RETURN | VK_ESCAPE if came.again => Key::Nothing,
        VK_RETURN => match (kind, focus, main) {
            (Some(Kind::Button { .. } | Kind::Link), Some(button), _) => Key::Press(button.id),
            (Some(Kind::Long { .. }), ..) => Key::Nothing,
            (_, _, Some(main)) => Key::Press(main),
            _ => Key::Nothing,
        },
        VK_ESCAPE => Key::Leave,
        VK_TAB if long => Key::Next { back: came.shift },
        VK_NEXT if !long => Key::Page { down: true },
        VK_PRIOR if !long => Key::Page { down: false },
        VK_END if came.control && !typing => Key::End { last: true },
        VK_HOME if came.control && !typing => Key::End { last: false },
        _ => Key::Windows,
    }
}

/// The key that a message of Windows brings to a window or to a control of it.
pub(crate) fn key_of(window: HWND, message: &MSG) -> Option<Came> {
    // SAFETY: the calls take windows and numbers.
    let (inside, shift, control) = unsafe {
        (
            message.hwnd == window || IsChild(window, message.hwnd) != 0,
            GetKeyState(i32::from(VK_SHIFT)) < 0,
            GetKeyState(i32::from(VK_CONTROL)) < 0,
        )
    };
    (inside && message.message == WM_KEYDOWN).then_some(Came {
        key: message.wParam as u16,
        again: message.lParam & (1 << 30) != 0,
        shift,
        control,
    })
}

/// Gives a message to Windows: first as the Tab key and the arrow keys go through the controls
/// of `window`, and else to the control that it is for.
pub(crate) fn pass_on(window: HWND, message: &MSG) {
    // The letter that Enter or Escape stands for would only make a field sound an alarm.
    let silent = message.message == WM_CHAR && matches!(message.wParam, 0x0d | 0x1b);
    // SAFETY: the message came from Windows and lives until the calls return.
    unsafe {
        if !silent && IsDialogMessageW(window, message) == 0 {
            TranslateMessage(message);
            DispatchMessageW(message);
        }
    }
}

/// The control of `window` that has the keyboard, or null.
pub(crate) fn focus_in(window: HWND) -> HWND {
    // SAFETY: the calls take windows.
    unsafe {
        let focus = GetFocus();
        if !focus.is_null() && IsChild(window, focus) != 0 {
            focus
        } else {
            null_mut()
        }
    }
}

/// Gives the keyboard to a control, when it is still one of this window.
pub(crate) fn give_focus(window: HWND, control: HWND) -> bool {
    // SAFETY: the calls take windows, and a window that is gone is none of `window`.
    unsafe {
        let there = !control.is_null() && IsChild(window, control) != 0;
        if there {
            SetFocus(control);
        }
        there
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SPACE, VK_TAB,
    };

    use super::{in_the_middle, what_key_does, Came, Key};
    use crate::face::{Face, Size};
    use crate::place::{Ground, Ink, Kind, Place, Placed};

    fn came(key: u16) -> Came {
        Came {
            key,
            again: false,
            shift: false,
            control: false,
        }
    }

    fn at(kind: Kind, id: u16) -> Placed {
        Placed {
            kind,
            id,
            text: String::new(),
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

    const BUTTON: Kind = Kind::Button { main: false };
    const FIELD: Kind = Kind::Field {
        secret: false,
        fixed: false,
        most: 9,
    };

    #[test]
    fn enter_presses_what_it_is_at_or_main() {
        let enter = |focus: Option<&Placed>, main| what_key_does(came(VK_RETURN), focus, main);

        assert_eq!(enter(None, Some(2)), Key::Press(2));
        assert_eq!(enter(Some(&at(BUTTON, 7)), Some(2)), Key::Press(7));
        assert_eq!(enter(Some(&at(Kind::Link, 7)), Some(2)), Key::Press(7));
        for kind in [Kind::Tick { on: false }, FIELD, Kind::Table] {
            assert_eq!(enter(Some(&at(kind, 7)), Some(2)), Key::Press(2));
            assert_eq!(enter(Some(&at(kind, 7)), None), Key::Nothing);
        }
        assert_eq!(
            enter(Some(&at(Kind::Long { tab: 0 }, 7)), Some(2)),
            Key::Nothing
        );
        assert_eq!(enter(None, None), Key::Nothing);
    }

    /// The window opened while a person still held the key down for the one before it.
    #[test]
    fn a_key_held_down_answers_nothing() {
        for key in [VK_RETURN, VK_ESCAPE] {
            let held = Came {
                again: true,
                ..came(key)
            };
            assert_eq!(
                what_key_does(held, Some(&at(BUTTON, 7)), Some(2)),
                Key::Nothing
            );
        }
        assert_eq!(what_key_does(came(VK_ESCAPE), None, Some(2)), Key::Leave);
    }

    /// The page scrolls also while the keyboard is at a button, and a long text keeps the keys
    /// it scrolls with itself. Out of it the Tab key leads on.
    #[test]
    fn the_keys_that_scroll() {
        let button = at(BUTTON, 7);
        let long = at(Kind::Long { tab: 0 }, 8);
        let to = |key, focus| what_key_does(came(key), Some(focus), None);

        assert_eq!(to(VK_NEXT, &button), Key::Page { down: true });
        assert_eq!(to(VK_PRIOR, &button), Key::Page { down: false });
        assert_eq!(to(VK_NEXT, &long), Key::Windows);
        assert_eq!(to(VK_TAB, &long), Key::Next { back: false });
        for (key, last) in [(VK_END, true), (VK_HOME, false)] {
            let held = Came {
                control: true,
                ..came(key)
            };
            assert_eq!(what_key_does(held, None, None), Key::End { last });
            let field = at(FIELD, 9);
            assert_eq!(what_key_does(held, Some(&field), None), Key::Windows);
            assert_eq!(what_key_does(came(key), None, None), Key::Windows);
        }
        for key in [VK_TAB, VK_SPACE, VK_DOWN] {
            assert_eq!(to(key, &button), Key::Windows);
        }
    }

    #[test]
    fn a_window_stands_wholly_on_the_screen() {
        let work = Place {
            x: -1536,
            y: 40,
            w: 1366,
            h: 728,
        };

        let small = in_the_middle(work, Size { w: 600, h: 400 });
        assert_eq!(
            small,
            Place {
                x: -1153,
                y: 204,
                w: 600,
                h: 400
            }
        );
        assert_eq!(in_the_middle(work, Size { w: 9000, h: 9000 }), work);
    }
}
