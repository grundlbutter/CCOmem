//! The small window that stands there while setup is at work. It only tells something: it has no
//! button and no X, and Escape and Alt+F4 do nothing to it.
//!
//! It lives on a thread of its own, so the work never waits for it and it never waits for the
//! work. Nobody is told when it cannot be shown, and the work goes on without it.

use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateDialogIndirectParamW, DestroyWindow, DispatchMessageW, GetMessageW, IsDialogMessageW,
    PostMessageW, TranslateMessage, DLGTEMPLATE, DS_CENTER, DS_MODALFRAME, DS_SETFONT, MSG,
    WM_NULL, WS_CAPTION, WS_CHILD, WS_POPUP, WS_VISIBLE,
};

/// The longest wait for the window to be gone.
const LONGEST_GOODBYE: Duration = Duration::from_secs(2);

/// The size of the window and the room around its text, in the units that Windows measures a
/// window of this kind with: they grow with the letters, and so with the scale of the screen.
const WIDTH: u16 = 240;
const ROOM: u16 = 16;

/// The height of one line of the text, and how many letters a line has room for at least, so
/// that the window is as high as its text asks for.
const LINE: u16 = 9;
const LETTERS: usize = 42;

/// The letters of Windows' own windows.
const FONT: (&str, u16) = ("Segoe UI", 9);

/// Where the window stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stand {
    /// In the middle of the screen.
    Middle,
    /// Where nobody sees it, without taking a key or a click from another window.
    #[cfg(test)]
    FarOff,
}

/// The window that says that setup is at work. It is gone when this value is dropped.
#[derive(Debug)]
pub struct Working {
    shared: Arc<Shared>,
    /// Ends when the thread of the window does.
    gone: Receiver<()>,
}

/// What the two threads tell each other.
#[derive(Debug, Default)]
struct Shared {
    /// The window, once it is there.
    window: AtomicIsize,
    /// The work is done.
    done: AtomicBool,
}

impl Working {
    /// Has the window appear, and comes back at once.
    pub fn show(title: &str, text: &str) -> Working {
        Working::standing(Stand::Middle, title, text)
    }

    fn standing(stand: Stand, title: &str, text: &str) -> Working {
        let shared = Arc::new(Shared::default());
        let (here, gone) = channel();
        let template = template(stand, title, text);
        let for_the_window = Arc::clone(&shared);
        // Without the thread there is no window, and that is all.
        let _ = thread::Builder::new().spawn(move || {
            live(&template, &for_the_window);
            drop(here);
        });
        Working { shared, gone }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        self.shared.done.store(true, Ordering::SeqCst);
        let window = self.shared.window.load(Ordering::SeqCst);
        if window != 0 {
            // SAFETY: the call takes any number for a window and refuses one that is none. The
            // message says nothing: it only wakes the thread of the window.
            unsafe { PostMessageW(window as HWND, WM_NULL, 0, 0) };
        }
        // So that the next window does not appear behind this one. It can only end by the time
        // or by the end of the thread: nothing is ever sent.
        let _ = self.gone.recv_timeout(LONGEST_GOODBYE);
    }
}

/// Makes the window and keeps it until the work is done.
fn live(template: &[u32], shared: &Shared) {
    // SAFETY: `template` begins with a whole `DLGTEMPLATE`, stands at an address that is a
    // multiple of four, and holds all that it says. `answer` is a function of the kind that is
    // asked for. This program's own module is what a null name stands for.
    let window = unsafe {
        CreateDialogIndirectParamW(
            GetModuleHandleW(null()),
            template.as_ptr().cast::<DLGTEMPLATE>(),
            null_mut(),
            Some(answer),
            0,
        )
    };
    if window.is_null() {
        return;
    }
    shared.window.store(window as isize, Ordering::SeqCst);

    let mut message = MSG::default();
    // The work may have ended before the window was there. Whoever ends it after this look finds
    // the window and wakes this thread.
    while !shared.done.load(Ordering::SeqCst) {
        // SAFETY: `message` is a place for one message, and after the call it holds one.
        unsafe {
            if GetMessageW(&mut message, null_mut(), 0, 0) <= 0 {
                break;
            }
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    shared.window.store(0, Ordering::SeqCst);
    // SAFETY: this thread made the window.
    unsafe { DestroyWindow(window) };
}

/// The height of the window for this text.
fn height(text: &str) -> u16 {
    let lines = text.chars().count().div_ceil(LETTERS).clamp(1, 12) as u16;
    2 * ROOM + lines * LINE
}

/// What the window does with a message: nothing of its own. So a wish to close it changes
/// nothing, and Windows does the rest.
unsafe extern "system" fn answer(_: HWND, _: u32, _: WPARAM, _: LPARAM) -> isize {
    0
}

/// The window as Windows takes it: a `DLGTEMPLATE` with its title and font, and one
/// `DLGITEMTEMPLATE` for the text. It is made of numbers of four bytes, so that it stands where
/// Windows wants it to.
fn template(stand: Stand, title: &str, text: &str) -> Vec<u32> {
    /// The text stands in the middle of its place, and an `&` in it is an `&`.
    const CENTERED: u32 = 0x1 | 0x80;
    /// The number that stands for Windows' own kind of window for a text.
    const A_TEXT: u16 = 0x82;

    let mut style = WS_POPUP | WS_CAPTION | DS_SETFONT as u32 | DS_MODALFRAME as u32;
    let (style, more, x) = match stand {
        Stand::Middle => {
            style |= WS_VISIBLE | DS_CENTER as u32;
            (style, 0, 0)
        }
        #[cfg(test)]
        Stand::FarOff => (style, tests::UNSEEN, -20_000_i16 as u16),
    };

    let mut words: Vec<u16> = Vec::new();
    let number = |words: &mut Vec<u16>, number: u32| {
        words.extend([number as u16, (number >> 16) as u16]);
    };
    let text_of = |words: &mut Vec<u16>, text: &str| {
        words.extend(text.encode_utf16().filter(|unit| *unit != 0).chain([0]));
    };
    number(&mut words, style);
    number(&mut words, more);
    // One thing in it, its place and its size, no menu, and the usual kind of window.
    let height = height(text);
    words.extend([1, x, 0, WIDTH, height, 0, 0]);
    text_of(&mut words, title);
    words.push(FONT.1);
    text_of(&mut words, FONT.0);

    if words.len() % 2 == 1 {
        words.push(0);
    }
    number(&mut words, WS_CHILD | WS_VISIBLE | CENTERED);
    number(&mut words, 0);
    words.extend([ROOM / 2, ROOM, WIDTH - ROOM, height - ROOM]);
    // No number of its own, the kind of window, the text, and nothing more.
    words.extend([0xFFFF, 0xFFFF, A_TEXT]);
    text_of(&mut words, text);
    words.push(0);

    if words.len() % 2 == 1 {
        words.push(0);
    }
    let (pairs, _) = words.as_chunks::<2>();
    pairs
        .iter()
        .map(|[low, high]| u32::from(*high) << 16 | u32::from(*low))
        .collect()
}

const _: () = assert!(size_of::<DLGTEMPLATE>() == 18);

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindow, GetWindowTextW, IsWindow, IsWindowVisible, SendMessageTimeoutW,
        GW_CHILD, IDCANCEL, SC_CLOSE, SMTO_ABORTIFHUNG, WM_CLOSE, WM_COMMAND, WM_SYSCOMMAND,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    use super::*;

    /// No button in the task bar, and no window that takes the keys.
    pub(super) const UNSEEN: u32 = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;

    /// Waits until the window is there. It is made far off the screen and is never shown.
    fn window_of(working: &Working) -> HWND {
        let began = Instant::now();
        loop {
            let window = working.shared.window.load(Ordering::SeqCst);
            if window != 0 {
                return window as HWND;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "no window");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn text_of(window: HWND) -> String {
        let mut text = [0_u16; 200];
        // SAFETY: `text` has the room that is said.
        let length = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) };
        String::from_utf16_lossy(&text[..length as usize])
    }

    /// It says its sentence, nobody can press it away, and it is gone with the value.
    #[test]
    fn it_stands_there_until_the_work_is_done() {
        let text = "Installing CCOmem. This takes up to a minute.";
        let working = Working::standing(Stand::FarOff, "CCOmem setup", text);
        let window = window_of(&working);

        // SAFETY: every call takes any window, and `class` has the room that is said.
        unsafe {
            assert_eq!(text_of(window), "CCOmem setup");
            let inside = GetWindow(window, GW_CHILD);
            assert_eq!(text_of(inside), text);
            let mut class = [0_u16; 20];
            let length = GetClassNameW(inside, class.as_mut_ptr(), class.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&class[..length as usize]),
                "Static"
            );
            assert_eq!(IsWindowVisible(window), 0, "a test shows no window");

            for (message, what) in [
                (WM_CLOSE, 0),
                (WM_SYSCOMMAND, SC_CLOSE as usize),
                (WM_COMMAND, IDCANCEL as usize),
            ] {
                let mut answer = 0;
                let sent = SendMessageTimeoutW(
                    window,
                    message,
                    what,
                    0,
                    SMTO_ABORTIFHUNG,
                    20_000,
                    &mut answer,
                );
                assert_ne!(sent, 0);
                assert_ne!(IsWindow(window), 0, "{message:#x}");
            }

            drop(working);
            assert_eq!(IsWindow(window), 0);
        }
    }

    /// The work can be done before the window is there, and many windows leave nothing behind.
    #[test]
    fn the_work_never_waits_for_it() {
        for _ in 0..20 {
            let began = Instant::now();
            let working = Working::standing(Stand::FarOff, "a", "b");
            drop(working);
            assert!(began.elapsed() < LONGEST_GOODBYE);
        }
    }

    /// The numbers of the template, as the documents of Windows name them.
    #[test]
    fn the_window_as_windows_takes_it() {
        let made = template(Stand::Middle, "a", "bc");

        let units: Vec<u16> = made
            .iter()
            .flat_map(|number| [*number as u16, (number >> 16) as u16])
            .collect();
        let font: Vec<u16> = "Segoe UI".encode_utf16().collect();
        let expected = [
            // A caption without an X, in the middle of the screen.
            &[0x08C0, 0x90C0, 0, 0, 1, 0, 0, 240, 41, 0, 0, 0x61, 0, 9][..],
            &font,
            &[0, 0],
            &[0x0081, 0x5000, 0, 0, 8, 16, 224, 25, 0xFFFF, 0xFFFF, 0x82],
            &[0x62, 0x63, 0, 0],
        ]
        .concat();
        assert_eq!(units[..expected.len()], expected);
        assert!(units[expected.len()..].iter().all(|unit| *unit == 0));
    }
}
