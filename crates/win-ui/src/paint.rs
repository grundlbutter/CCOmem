//! The colours of a window. They are the colours of the person's Windows. Only where Windows
//! shows its ordinary light colours are a few of this program's own among them, for the signs
//! and for the ground of a question and a hint. With a contrast theme there are none.

use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::COLORREF;
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, GetSysColor, COLOR_3DLIGHT, COLOR_BTNFACE, COLOR_GRAYTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, HBRUSH,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST};

use crate::place::{Ground, Ink};

/// What Windows says about contrast themes (its `HIGHCONTRASTW`). `windows-sys` has it only
/// together with all the calls for screen readers.
#[repr(C)]
struct Contrast {
    size: u32,
    flags: u32,
    theme: *mut u16,
}

/// In [`Contrast::flags`]: a contrast theme is on.
const CONTRAST_ON: u32 = 1;

/// The colours that a person's Windows has now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct System {
    page: COLORREF,
    text: COLORREF,
    edge: COLORREF,
    dim: COLORREF,
    line: COLORREF,
    /// A contrast theme is on.
    contrast: bool,
}

/// A colour from its red, its green and its blue.
const fn rgb(red: u32, green: u32, blue: u32) -> COLORREF {
    red | (green << 8) | (blue << 16)
}

const GREEN: COLORREF = rgb(0x10, 0x7c, 0x41);
const AMBER: COLORREF = rgb(0xa3, 0x4a, 0x08);
const BLUE: COLORREF = rgb(0x00, 0x33, 0x99);
const QUESTION: COLORREF = rgb(0xff, 0xf7, 0xed);
const HINT: COLORREF = rgb(0xee, 0xf5, 0xfc);

impl System {
    /// Whether the colours of this program can be read on the person's page.
    fn light(self) -> bool {
        let part = |by: u32| (self.page >> by) & 0xff;
        !self.contrast && part(0) + part(8) + part(16) >= 3 * 0xe0
    }

    fn ink(self, ink: Ink) -> COLORREF {
        match ink {
            Ink::Dim if !self.contrast => self.dim,
            Ink::Blue if self.light() => BLUE,
            Ink::Green if self.light() => GREEN,
            Ink::Amber if self.light() => AMBER,
            _ => self.text,
        }
    }

    fn ground(self, ground: Ground) -> COLORREF {
        match ground {
            Ground::Question if self.light() => QUESTION,
            Ground::Hint if self.light() => HINT,
            Ground::Page | Ground::Question | Ground::Hint => self.page,
            // The letters of a page cannot be read on the edge of every contrast theme.
            Ground::Edge if self.contrast => self.page,
            Ground::Edge => self.edge,
            Ground::Line if self.contrast => self.text,
            Ground::Line => self.line,
        }
    }
}

const GROUNDS: [Ground; 5] = [
    Ground::Page,
    Ground::Edge,
    Ground::Question,
    Ground::Hint,
    Ground::Line,
];

/// The colours of a window, and a brush for each ground.
pub(crate) struct Paint {
    system: System,
    brushes: [HBRUSH; GROUNDS.len()],
}

impl Paint {
    /// The colours that Windows has now.
    pub(crate) fn now() -> Paint {
        let mut contrast = Contrast {
            size: size_of::<Contrast>() as u32,
            flags: 0,
            theme: null_mut(),
        };
        // SAFETY: asked for this value, Windows writes one `HIGHCONTRASTW`: `contrast` is one,
        // and it says its size. The colours are only read.
        let system = unsafe {
            let told = SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.size,
                (&raw mut contrast).cast(),
                0,
            );
            System {
                page: GetSysColor(COLOR_WINDOW),
                text: GetSysColor(COLOR_WINDOWTEXT),
                edge: GetSysColor(COLOR_BTNFACE),
                dim: GetSysColor(COLOR_GRAYTEXT),
                line: GetSysColor(COLOR_3DLIGHT),
                contrast: told != 0 && contrast.flags & CONTRAST_ON != 0,
            }
        };
        // SAFETY: a colour is a number, and the brush is deleted when this value is dropped.
        let brushes = GROUNDS.map(|ground| unsafe { CreateSolidBrush(system.ground(ground)) });
        Paint { system, brushes }
    }

    /// Whether the other one has the same colours.
    pub(crate) fn same(&self, other: &Paint) -> bool {
        self.system == other.system
    }

    /// Whether a contrast theme is on.
    pub(crate) fn contrast(&self) -> bool {
        self.system.contrast
    }

    pub(crate) fn ink(&self, ink: Ink) -> COLORREF {
        self.system.ink(ink)
    }

    pub(crate) fn ground(&self, ground: Ground) -> COLORREF {
        self.system.ground(ground)
    }

    /// The brush of a ground. It is good for as long as this value.
    pub(crate) fn brush(&self, ground: Ground) -> HBRUSH {
        let at = GROUNDS.iter().position(|one| *one == ground).unwrap_or(0);
        self.brushes.get(at).copied().unwrap_or_default()
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        for brush in self.brushes {
            // SAFETY: each was made by `now`, and no window paints with it any more.
            unsafe { DeleteObject(brush) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{rgb, System, GROUNDS};
    use crate::place::{Ground, Ink};

    const INKS: [Ink; 5] = [Ink::Plain, Ink::Dim, Ink::Blue, Ink::Green, Ink::Amber];

    const ORDINARY: System = System {
        page: rgb(255, 255, 255),
        text: 0,
        edge: rgb(240, 240, 240),
        dim: rgb(109, 109, 109),
        line: rgb(227, 227, 227),
        contrast: false,
    };

    /// How well one colour is read on another, by the formula of the WCAG.
    fn contrast(one: u32, other: u32) -> f64 {
        let light = |colour: u32| {
            let part = |by: u32| {
                let value = f64::from((colour >> by) & 0xff) / 255.0;
                if value <= 0.03928 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(0) + 0.7152 * part(8) + 0.0722 * part(16) + 0.05
        };
        let (one, other) = (light(one), light(other));
        one.max(other) / one.min(other)
    }

    /// Every text can be read on every ground that it can stand on.
    #[test]
    fn every_ink_is_read_on_every_ground() {
        for ink in INKS {
            for ground in GROUNDS {
                if ground != Ground::Line {
                    let read = contrast(ORDINARY.ink(ink), ORDINARY.ground(ground));
                    assert!(read >= 4.5, "{ink:?} on {ground:?}: {read}");
                }
            }
        }
    }

    /// With a contrast theme, and where a person chose a dark page, there are only colours of
    /// Windows, and those in the pairs that Windows gives.
    #[test]
    fn a_theme_of_the_person_is_kept() {
        let contrast = System {
            page: 0,
            text: rgb(255, 255, 255),
            edge: rgb(0, 0, 90),
            dim: rgb(0, 255, 0),
            line: 7,
            contrast: true,
        };
        for ink in INKS {
            assert_eq!(contrast.ink(ink), contrast.text);
        }
        for ground in GROUNDS {
            let expected = if ground == Ground::Line {
                contrast.text
            } else {
                contrast.page
            };
            assert_eq!(contrast.ground(ground), expected, "{ground:?}");
        }

        let dark = System {
            contrast: false,
            ..contrast
        };
        for ink in [Ink::Blue, Ink::Green, Ink::Amber] {
            assert_eq!(dark.ink(ink), dark.text);
        }
        assert_eq!(dark.ground(Ground::Question), dark.page);
    }
}
