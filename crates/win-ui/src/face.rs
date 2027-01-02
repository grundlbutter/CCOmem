//! How large everything is, and which letters the texts have.
//!
//! The first half only counts. The second half asks Windows for the letters of its own
//! messages and measures texts with them.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, DrawTextW, GetDC, ReleaseDC, SelectObject, DT_CALCRECT,
    DT_EDITCONTROL, DT_EXPANDTABS, DT_NOPREFIX, DT_WORDBREAK, FIXED_PITCH, HFONT, LOGFONTW,
};
use windows_sys::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::layout::wide;
use crate::text_size;

/// The scaling at which one unit is one pixel.
pub(crate) const PLAIN_DPI: u32 = 96;

/// How large things are on one screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scale {
    /// The scaling of the screen, as Windows counts it: 96 is 100 percent.
    pub(crate) dpi: u32,
    /// The size of text that the person set in Windows, in percent.
    pub(crate) text: u32,
}

impl Scale {
    /// So many pixels are this many units. Distances and edges go by it.
    pub(crate) fn px(self, units: i32) -> i32 {
        scaled(units, self.dpi, PLAIN_DPI)
    }

    /// As [`px`](Self::px), for what has to grow with the text as well, such as the width of a
    /// column.
    pub(crate) fn with_text(self, units: i32) -> i32 {
        scaled(self.px(units), self.text, 100)
    }
}

/// `value` times `by` over `of`, to the nearest whole number. What is too large for a number
/// of Windows is the largest one.
fn scaled(value: i32, by: u32, of: u32) -> i32 {
    let (value, by, of) = (i64::from(value), i64::from(by), i64::from(of.max(1)));
    let half = if value < 0 { -of / 2 } else { of / 2 };
    i32::try_from((value * by + half) / of).unwrap_or(i32::MAX)
}

/// The kinds of letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Face {
    /// An ordinary text.
    Body,
    /// An ordinary text in bold.
    Bold,
    /// A long text in letters of one width.
    Mono,
    /// The one large line of a window or a page.
    Headline,
    /// The short code that a person compares.
    Code,
    /// The sign before a line.
    Sign,
    /// The sign before a headline.
    LargeSign,
}

/// Every kind, in the order in which [`Fonts`] keeps them.
pub(crate) const FACES: [Face; 7] = [
    Face::Body,
    Face::Bold,
    Face::Mono,
    Face::Headline,
    Face::Code,
    Face::Sign,
    Face::LargeSign,
];

impl Face {
    /// The size of the letters, when an ordinary text has `body`.
    fn size(self, body: i32) -> i32 {
        match self {
            Face::Body | Face::Bold => body,
            Face::Mono => body * 13 / 14,
            Face::Headline => body * 3 / 2,
            Face::Code | Face::LargeSign => body * 2,
            Face::Sign => body * 8 / 7,
        }
    }
}

/// The size of an ordinary text in a window that Windows makes itself, in units.
pub(crate) const MESSAGE_TEXT: i32 = 12;

/// The size of an ordinary text in the main window, in units. It is the size that the windows
/// of Windows 11 have.
pub(crate) const PAGE_TEXT: i32 = 14;

/// How large a text is, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) w: i32,
    pub(crate) h: i32,
}

/// Something that says how large a text becomes: in these letters, and broken into lines of at
/// most so many pixels.
pub(crate) type Measure<'a> = &'a dyn Fn(&str, Face, i32) -> Size;

/// The letters of a window at one scale.
pub(crate) struct Fonts {
    made: [HFONT; FACES.len()],
}

impl Fonts {
    /// The letters that Windows uses for its own messages, with an ordinary text of `body`
    /// units.
    pub(crate) fn new(scale: Scale, body: i32) -> Fonts {
        let message = message_letters(scale.dpi);
        // Windows itself makes the letters of its messages larger on some versions when a
        // person asks for larger text, so the two are compared and not multiplied.
        let size = scale.with_text(body).max(scaled(
            message.lfHeight.abs(),
            body as u32,
            MESSAGE_TEXT as u32,
        ));
        let made = FACES.map(|face| {
            let letters = letters(&message, face, face.size(size));
            // SAFETY: `letters` is a whole `LOGFONTW` whose name ends with a zero.
            unsafe { CreateFontIndirectW(&letters) }
        });
        Fonts { made }
    }

    /// The letters of this kind. They are good for as long as this value.
    pub(crate) fn get(&self, face: Face) -> HFONT {
        let at = FACES.iter().position(|one| *one == face).unwrap_or(0);
        self.made.get(at).copied().unwrap_or(null_mut())
    }

    /// How large `text` becomes: see [`Measure`]. An empty text is one line high.
    pub(crate) fn measure(&self, text: &str, face: Face, width: i32) -> Size {
        let units = wide(if text.is_empty() { " " } else { text });
        let mut place = RECT {
            left: 0,
            top: 0,
            right: width.clamp(1, 0x3fff_ffff),
            bottom: 0,
        };
        // SAFETY: the picture of the whole screen is borrowed and given back, with the letters
        // it had. `units` ends with a zero, and the call only writes into `place`: it is asked
        // for the size and draws nothing.
        unsafe {
            let screen = GetDC(null_mut());
            let before = SelectObject(screen, self.get(face));
            DrawTextW(
                screen,
                units.as_ptr(),
                -1,
                &mut place,
                DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL | DT_EXPANDTABS,
            );
            SelectObject(screen, before);
            ReleaseDC(null_mut(), screen);
        }
        Size {
            w: if text.is_empty() {
                0
            } else {
                place.right - place.left
            },
            h: place.bottom - place.top,
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in self.made {
            // SAFETY: each was made by `new`, and whoever holds this value lets it go only
            // after the controls that were drawn with it.
            unsafe { DeleteObject(font) };
        }
    }
}

/// The letters that Windows uses for its own messages at this scaling.
fn message_letters(dpi: u32) -> LOGFONTW {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..NONCLIENTMETRICSW::default()
    };
    let none: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS = 0;
    // SAFETY: asked for these values, Windows writes one `NONCLIENTMETRICSW`: `metrics` is
    // one, and it says its size.
    let told = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&raw mut metrics).cast(),
            none,
            dpi,
        )
    };
    if told != 0 && metrics.lfMessageFont.lfHeight != 0 {
        return metrics.lfMessageFont;
    }
    // SAFETY: a `LOGFONTW` is numbers only, and all of them may be zero.
    let mut letters: LOGFONTW = unsafe { zeroed() };
    letters.lfHeight = -scaled(MESSAGE_TEXT, dpi, PLAIN_DPI);
    name(&mut letters, "Segoe UI");
    letters
}

/// Writes the name of a family of letters.
fn name(letters: &mut LOGFONTW, family: &str) {
    letters.lfFaceName = [0; 32];
    // The last place stays a zero.
    for (place, unit) in letters
        .lfFaceName
        .iter_mut()
        .take(31)
        .zip(family.encode_utf16())
    {
        *place = unit;
    }
}

/// The name of the family of these letters.
fn family(letters: &LOGFONTW) -> String {
    let units: Vec<u16> = letters
        .lfFaceName
        .iter()
        .copied()
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The letters of one kind, from those of Windows' messages.
fn letters(message: &LOGFONTW, face: Face, size: i32) -> LOGFONTW {
    let mut letters = *message;
    // A size below zero is the size of the letters, without the room above them.
    letters.lfHeight = -size;
    letters.lfWidth = 0;
    match face {
        Face::Body => {}
        Face::Bold => letters.lfWeight = 700,
        Face::Headline => {
            // Windows has the half bold letters of its own family under a name of their own.
            if family(message) == "Segoe UI" {
                name(&mut letters, "Segoe UI Semibold");
                letters.lfWeight = 600;
            } else {
                letters.lfWeight = 700;
            }
        }
        Face::Mono => {
            letters.lfPitchAndFamily = FIXED_PITCH as _;
            name(&mut letters, "Consolas");
        }
        Face::Code => {
            letters.lfWeight = 700;
            letters.lfPitchAndFamily = FIXED_PITCH as _;
            name(&mut letters, "Consolas");
        }
        Face::Sign | Face::LargeSign => {
            letters.lfWeight = 700;
            name(&mut letters, "Segoe UI Symbol");
        }
    }
    letters
}

/// The scale of a window on a screen with this scaling.
pub(crate) fn scale_at(dpi: u32) -> Scale {
    Scale {
        dpi: if dpi == 0 { PLAIN_DPI } else { dpi },
        text: text_size::percent(),
    }
}

#[cfg(test)]
mod tests {
    use super::{scaled, Face, Fonts, Scale, FACES, MESSAGE_TEXT, PAGE_TEXT};

    const ONE: Scale = Scale { dpi: 96, text: 100 };

    #[test]
    fn units_become_pixels() {
        for (dpi, units, pixels) in [(96, 10, 10), (144, 10, 15), (120, 10, 13), (216, 12, 27)] {
            assert_eq!(
                Scale { dpi, text: 100 }.px(units),
                pixels,
                "{units} at {dpi}"
            );
        }
        assert_eq!(scaled(-10, 120, 96), -13);
        assert_eq!(scaled(i32::MAX, 300, 100), i32::MAX);
        assert_eq!(
            Scale {
                dpi: 192,
                text: 150
            }
            .with_text(10),
            30
        );
    }

    /// Every kind is there, and a larger scale or a larger text makes each of them larger.
    #[test]
    fn letters_grow_with_the_scale_and_the_text() {
        let text = "Your data stays yours";
        let wide = |scale, face| {
            Fonts::new(scale, MESSAGE_TEXT)
                .measure(text, face, i32::MAX)
                .w
        };

        for face in FACES {
            let plain = wide(ONE, face);
            assert!(plain > 0, "{face:?}");
            for larger in [
                Scale {
                    dpi: 144,
                    text: 100,
                },
                Scale { dpi: 96, text: 150 },
            ] {
                let grown = wide(larger, face);
                assert!(
                    (plain * 13 / 10..=plain * 17 / 10).contains(&grown),
                    "{face:?}: {plain} became {grown}"
                );
            }
        }
        assert!(wide(ONE, Face::Bold) > wide(ONE, Face::Body));
        assert!(wide(ONE, Face::Headline) > wide(ONE, Face::Bold));
        let page = Fonts::new(ONE, PAGE_TEXT)
            .measure(text, Face::Body, i32::MAX)
            .w;
        assert!(page > wide(ONE, Face::Body));
    }

    /// A narrow place makes more lines, and no line is wider than it: also a word that is
    /// longer than a line is broken and not cut.
    #[test]
    fn a_text_is_broken_to_the_width() {
        let fonts = Fonts::new(ONE, PAGE_TEXT);
        let line = fonts.measure("", Face::Body, 100).h;
        assert!(line >= 14);

        for text in ["some words that are longer than one line", &"W".repeat(64)] {
            let broken = fonts.measure(text, Face::Body, 100);
            assert!(broken.w <= 100, "{broken:?}");
            assert!(broken.h >= 3 * line, "{broken:?}");
        }
        assert_eq!(fonts.measure("one\ntwo", Face::Body, 500).h, 2 * line);
    }

    /// An `&` is a letter like every other.
    #[test]
    fn the_sign_and_is_measured() {
        let fonts = Fonts::new(ONE, PAGE_TEXT);
        let wide = |text| fonts.measure(text, Face::Body, 1000).w;

        assert!(wide("a&b") > wide("ab"));
    }
}
