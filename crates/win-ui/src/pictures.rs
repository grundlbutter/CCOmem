//! Pictures of the windows, for who builds them and for the documents. No program of CCOmem
//! calls this.
//!
//! The windows are made on a desktop of their own, which no screen shows: nothing comes onto
//! the screen of the person at this PC, and no window of theirs loses the keyboard.

use std::ptr::null_mut;

use ccomem_notice::Notice;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, PeekMessageW, SetWindowPos, ShowWindow, MSG, PM_REMOVE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_SHOWNORMAL,
};

use crate::desk::on_a_desk;
use crate::face::{Scale, Size};
use crate::layout::{layout, Before};
use crate::main_window::App;
use crate::notice_window::{NoticeWindow, Pretend};
use crate::pages::Pages;
use crate::place::Place;
use crate::{UiError, Wake};

#[link(name = "user32")]
unsafe extern "system" {
    /// Lets a window draw itself into a picture. `windows-sys` has it only among the calls for
    /// printers.
    fn PrintWindow(window: HWND, picture: HDC, flags: u32) -> i32;
}

/// For [`PrintWindow`]: also what is not drawn with the calls for plain pictures.
const ALL_OF_IT: u32 = 2;

/// A picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    /// How wide it is, in pixels.
    pub width: u32,
    /// How high it is.
    pub height: u32,
    /// Blue, green, red and a byte without a meaning for each pixel, from the top on.
    pub pixels: Vec<u8>,
}

impl Bitmap {
    /// The picture as a file that ends with `.bmp`.
    pub fn file(&self) -> Vec<u8> {
        let start = 14 + 40;
        let length = start + self.pixels.len() as u32;
        let mut bytes = b"BM".to_vec();
        for value in [length, 0, start, 40, self.width] {
            bytes.extend(value.to_le_bytes());
        }
        // A height below zero says that the first row is the highest.
        bytes.extend((-(self.height as i32)).to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(32u16.to_le_bytes());
        bytes.extend([0u8; 24]);
        bytes.extend(&self.pixels);
        bytes
    }
}

/// How large the window of a picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Large {
    /// The scaling, in percent.
    pub scaling: u32,
    /// The size of text that a person sets in Windows, in percent.
    pub text: u32,
    /// The width of the screen, or of the main window, in pixels. 0 takes the usual size.
    pub width: i32,
    /// The height of it.
    pub height: i32,
}

impl Large {
    fn scale(self) -> Scale {
        Scale {
            dpi: self.scaling * 96 / 100,
            text: self.text,
        }
    }
}

/// A picture of the main window with one of its pages. `make` is called on a thread of its own.
pub fn of_page(
    which: usize,
    large: Large,
    make: impl FnOnce(Wake) -> Box<dyn Pages> + Send + 'static,
) -> Result<Bitmap, UiError> {
    on_a_desk(move || {
        let app = App::new(Box::new(|_, _| true), Some(large.scale()))?;
        let mut pages = make(app.wake());
        app.open_at(which, pages.as_mut());
        if large.width > 0 && large.height > 0 {
            let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            let (w, h) = (large.width, large.height);
            // SAFETY: the call takes a window of this thread and numbers.
            unsafe { SetWindowPos(app.window(), null_mut(), 0, 0, w, h, how) };
        }
        // A guarded button is grey for its first second, and then Windows takes a moment to draw
        // it anew. The picture shows it as it stays.
        let mut guarded = true;
        while guarded {
            guarded = app.guards();
            settle(|message| app.take(message));
            app.work(pages.as_mut());
        }
        Ok(draw(app.window()))
    })
}

/// A picture of the notice, as new, on a screen of this size. With `ticked_before` it says that
/// the box was ticked before.
pub fn of_notice(notice: &Notice, ticked_before: bool, large: Large) -> Result<Bitmap, UiError> {
    let ticked_once = ticked_before;
    let layout = layout(notice, Before::New { ticked_once })?;
    on_a_desk(move || {
        let (w, h) = match (large.width, large.height) {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ => (3840, 2160),
        };
        let pretend = Pretend {
            scale: large.scale(),
            work: Place { x: 0, y: 0, w, h },
        };
        let window = NoticeWindow::new(&layout, null_mut(), Some(pretend))?;
        // SAFETY: the call takes a window of this thread and a number.
        unsafe { ShowWindow(window.window(), SW_SHOWNORMAL) };
        window.focus_main();
        settle(|message| window.take(message));
        Ok(draw(window.window()))
    })
}

/// Lets the windows of this thread do what they still have to.
fn settle(take: impl Fn(&MSG)) {
    let mut message = MSG::default();
    for _ in 0..20 {
        // SAFETY: the call writes one `MSG`.
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            take(&message);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Lets a window draw itself with everything in it.
fn draw(window: HWND) -> Bitmap {
    let mut place = RECT::default();
    // SAFETY: each picture and each place to draw on is made, used and let go here, with what
    // it had before put back first. `pixels` has room for the rows that are asked for.
    unsafe {
        GetWindowRect(window, &mut place);
        let Size { w, h } = Size {
            w: place.right - place.left,
            h: place.bottom - place.top,
        };
        let screen = GetDC(null_mut());
        let on = CreateCompatibleDC(screen);
        let picture = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(on, picture);
        PrintWindow(window, on, ALL_OF_IT);
        SelectObject(on, before);
        let mut how = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let rows = pixels.as_mut_ptr().cast();
        GetDIBits(on, picture, 0, h as u32, rows, &mut how, DIB_RGB_COLORS);
        DeleteObject(picture);
        DeleteDC(on);
        ReleaseDC(null_mut(), screen);
        // Around a window Windows keeps a few pixels for the mouse, which are not seen.
        let mut inside = RECT::default();
        GetClientRect(window, &mut inside);
        let side = ((w - inside.right) / 2 - 1).max(0);
        cut(&pixels, w, side, h - side)
    }
}

/// The picture without `side` pixels at its left and its right, and with the first `h` rows.
fn cut(pixels: &[u8], w: i32, side: i32, h: i32) -> Bitmap {
    let (from, to) = ((side * 4) as usize, ((w - side) * 4) as usize);
    let rows = pixels.chunks_exact((w * 4) as usize).take(h as usize);
    let rows = rows.filter_map(|row| row.get(from..to));
    Bitmap {
        width: (w - 2 * side) as u32,
        height: h as u32,
        pixels: rows.flatten().copied().collect(),
    }
}
