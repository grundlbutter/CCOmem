//! The pictures of CCOmem, drawn by plain counting: the icon beside the clock in its four
//! states, and the icon of the window. The first of them is the sign of the program itself.
//!
//! This file uses nothing but the standard library and nothing else of this crate, so a build
//! script can take it in by its path and write the same picture into a program's file:
//!
//! ```text
//! #[path = "../win-ui/src/icon_picture.rs"]
//! mod icon_picture;
//! // ...
//! let bytes = icon_picture::file(icon_picture::Picture::Sends, &icon_picture::SIZES);
//! std::fs::write(out.join("ccomem.ico"), bytes)?;
//! ```
//!
//! The four differ in their shape and in the sign on them, and not only in their colour.

#![forbid(unsafe_code)]

/// Which picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    /// Something is sent: a filled box with an arrow. It is the sign of the program as well.
    Sends,
    /// Nothing to do but to wait: a filled circle with three dots.
    Waits,
    /// The person is needed: a triangle with an exclamation mark.
    Asks,
    /// Nothing to say yet: an empty box with a dash.
    Nothing,
}

/// The sizes, in pixels, that Windows asks for beside the clock, in a window, in the taskbar
/// and in the Start menu, at the usual scalings.
pub const SIZES: [u32; 7] = [16, 20, 24, 28, 32, 40, 48];

/// A colour: red, green and blue.
type Colour = [u8; 3];

const GREEN: Colour = [0x10, 0x7c, 0x41];
const AMBER: Colour = [0xc2, 0x57, 0x0c];
const BLUE: Colour = [0x3b, 0x6e, 0xa5];
const GREY: Colour = [0x6b, 0x72, 0x80];
const WHITE: Colour = [0xff, 0xff, 0xff];

/// How many points of a pixel are looked at, in each direction.
const POINTS: u32 = 8;

/// The side of the field on which the pictures are described.
const SIDE: f32 = 16.0;

/// The picture, `size` pixels wide and high: red, green, blue and how solid it is for each
/// pixel, row by row from the top.
pub fn pixels(picture: Picture, size: u32) -> Vec<u8> {
    let mut all = Vec::with_capacity((size * size * 4) as usize);
    let step = SIDE / (size * POINTS) as f32;
    for row in 0..size {
        for column in 0..size {
            let mut sums = [0u32; 3];
            let mut solid = 0;
            for point in 0..POINTS * POINTS {
                let x = (column * POINTS + point % POINTS) as f32 + 0.5;
                let y = (row * POINTS + point / POINTS) as f32 + 0.5;
                if let Some(colour) = colour_at(picture, x * step, y * step) {
                    solid += 1;
                    for (sum, part) in sums.iter_mut().zip(colour) {
                        *sum += u32::from(part);
                    }
                }
            }
            let of = solid.max(1);
            all.extend(sums.map(|sum| ((sum + of / 2) / of) as u8));
            all.push((solid * 255 / (POINTS * POINTS)) as u8);
        }
    }
    all
}

/// The colour of a picture at one point of its field, or none where it is clear.
fn colour_at(picture: Picture, x: f32, y: f32) -> Option<Colour> {
    let sign = |ground, on| Some(if on { WHITE } else { ground });
    match picture {
        Picture::Sends if in_box(x, y, 0.5, 3.0) => {
            let shaft = along(x, y, (3.8, 8.0), (11.0, 8.0), 0.95);
            let head = along(x, y, (8.2, 4.7), (11.6, 8.0), 0.95)
                || along(x, y, (8.2, 11.3), (11.6, 8.0), 0.95);
            sign(GREEN, shaft || head)
        }
        Picture::Waits if near(x, y, (8.0, 8.0), 7.3) => {
            let dots = [4.4, 8.0, 11.6];
            sign(BLUE, dots.iter().any(|dot| near(x, y, (*dot, 8.0), 1.25)))
        }
        Picture::Asks if in_triangle(x, y) => {
            let line = along(x, y, (8.0, 6.0), (8.0, 9.4), 0.95);
            sign(AMBER, line || near(x, y, (8.0, 12.2), 1.1))
        }
        Picture::Nothing if in_box(x, y, 1.0, 3.0) => {
            let inside = in_box(x, y, 2.6, 1.6);
            let dash = along(x, y, (5.2, 8.0), (10.8, 8.0), 0.95);
            sign(GREY, inside && !dash)
        }
        _ => None,
    }
}

/// Whether a point is at most `by` from another.
fn near(x: f32, y: f32, of: (f32, f32), by: f32) -> bool {
    (x - of.0).powi(2) + (y - of.1).powi(2) <= by * by
}

/// Whether a point is at most `by` from the line between two others.
fn along(x: f32, y: f32, from: (f32, f32), to: (f32, f32), by: f32) -> bool {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let on = ((x - from.0) * dx + (y - from.1) * dy) / (dx * dx + dy * dy);
    let on = on.clamp(0.0, 1.0);
    near(x, y, (from.0 + on * dx, from.1 + on * dy), by)
}

/// Whether a point is in a box with round corners that leaves `edge` free on all sides.
fn in_box(x: f32, y: f32, edge: f32, round: f32) -> bool {
    let inner = |value: f32| value.clamp(edge + round, SIDE - edge - round);
    near(x, y, (inner(x), inner(y)), round)
}

/// Whether a point is in the triangle, whose corners are round.
fn in_triangle(x: f32, y: f32) -> bool {
    let round = 1.4;
    let corners = [(8.0, 2.2), (14.2, 13.6), (1.8, 13.6)];
    let [top, right, left] = corners;
    // Right of the left side, left of the right one and above the lowest one.
    let beside = |from: (f32, f32), to: (f32, f32)| {
        (to.0 - from.0) * (y - from.1) - (to.1 - from.1) * (x - from.0) >= 0.0
    };
    (beside(top, right) && beside(right, left) && beside(left, top))
        || along(x, y, top, right, round)
        || along(x, y, right, left, round)
        || along(x, y, left, top, round)
}

/// The picture as Windows keeps it in a program's file and in an icon file: a bitmap with the
/// lowest row first, and after it the old mask of one bit for each pixel.
pub fn resource(picture: Picture, size: u32) -> Vec<u8> {
    let row = size.div_ceil(32) * 4;
    let mut bytes = Vec::new();
    for value in [40, size, size * 2] {
        bytes.extend(value.to_le_bytes());
    }
    // One plane, 32 bits for each pixel, and not packed.
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(32u16.to_le_bytes());
    for value in [0, size * size * 4 + row * size, 0, 0, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    let pixels = pixels(picture, size);
    let rows = || pixels.chunks_exact((size * 4) as usize).rev();
    for pixel in rows().flat_map(|row| row.chunks_exact(4)) {
        if let [red, green, blue, solid] = pixel {
            bytes.extend([blue, green, red, solid]);
        }
    }
    // The mask says which pixels are clear, for what does not know how solid a pixel is.
    for one in rows() {
        let mut mask = vec![0u8; row as usize];
        for (at, pixel) in one.chunks_exact(4).enumerate() {
            if pixel.last().is_some_and(|solid| *solid < 128) {
                if let Some(byte) = mask.get_mut(at / 8) {
                    *byte |= 0x80 >> (at % 8);
                }
            }
        }
        bytes.extend(mask);
    }
    bytes
}

/// An icon file with the picture in each of these sizes, which are all below 256.
pub fn file(picture: Picture, sizes: &[u32]) -> Vec<u8> {
    let pictures: Vec<Vec<u8>> = sizes.iter().map(|size| resource(picture, *size)).collect();
    let mut bytes = Vec::new();
    for value in [0, 1, sizes.len() as u16] {
        bytes.extend(value.to_le_bytes());
    }
    let mut at = 6 + 16 * sizes.len() as u32;
    for (size, picture) in sizes.iter().zip(&pictures) {
        bytes.extend([*size as u8, *size as u8, 0, 0]);
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(32u16.to_le_bytes());
        bytes.extend((picture.len() as u32).to_le_bytes());
        bytes.extend(at.to_le_bytes());
        at += picture.len() as u32;
    }
    bytes.extend(pictures.into_iter().flatten());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Picture; 4] = [
        Picture::Sends,
        Picture::Waits,
        Picture::Asks,
        Picture::Nothing,
    ];

    /// The four can be told apart without colours, in every size: by their shape, and by the
    /// light and dark on them.
    #[test]
    fn the_four_differ_without_colours() {
        for size in SIZES {
            let light: Vec<Vec<u32>> = ALL
                .iter()
                .map(|picture| {
                    pixels(*picture, size)
                        .chunks_exact(4)
                        .map(|one| {
                            let [red, green, blue, solid] = [0, 1, 2, 3].map(|at| one[at]);
                            let sum = u32::from(red) * 3 + u32::from(green) * 6 + u32::from(blue);
                            sum / 10 * u32::from(solid) / 255 + 255 - u32::from(solid)
                        })
                        .collect()
                })
                .collect();
            for (at, one) in light.iter().enumerate() {
                for (other_at, other) in light.iter().enumerate().skip(at + 1) {
                    let far = one.iter().zip(other).filter(|(a, b)| a.abs_diff(**b) > 60);
                    let least = (size * size / 6) as usize;
                    assert!(far.count() > least, "{at} and {other_at} at {size}");
                }
            }
        }
    }

    /// The corners are clear and the sign in the middle is there.
    #[test]
    fn a_picture_is_clear_around_and_solid_within() {
        for picture in ALL {
            for size in SIZES {
                let pixels = pixels(picture, size);
                assert_eq!(pixels.len(), (size * size * 4) as usize);
                let solid = |x: u32, y: u32| pixels[((y * size + x) * 4 + 3) as usize];
                assert!(solid(0, 0) < 128, "{picture:?} {size}");
                assert!(solid(size - 1, 0) < 128, "{picture:?} {size}");
                assert_eq!(solid(size / 2, size / 2), 255, "{picture:?} {size}");
            }
        }
    }

    /// The parts of the file stand where its own list says, and nothing is left over.
    #[test]
    fn an_icon_file_says_where_each_size_is() {
        let file = file(Picture::Sends, &SIZES);

        let two = |at: usize| u16::from_le_bytes([file[at], file[at + 1]]);
        let four = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().expect("four"));
        assert_eq!([two(0), two(2), two(4)], [0, 1, SIZES.len() as u16]);
        let mut end = 6 + 16 * SIZES.len();
        for (at, size) in SIZES.iter().enumerate() {
            let row = 6 + 16 * at;
            assert_eq!(u32::from(file[row]), *size);
            assert_eq!(u32::from(file[row + 1]), *size);
            let (length, start) = (four(row + 8) as usize, four(row + 12) as usize);
            assert_eq!(start, end);
            assert_eq!(file[start..start + length], resource(Picture::Sends, *size));
            assert_eq!(four(start), 40);
            assert_eq!(four(start + 8), size * 2);
            end = start + length;
        }
        assert_eq!(end, file.len());
    }
}
