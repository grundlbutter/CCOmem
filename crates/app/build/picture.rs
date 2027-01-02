//! The sign of the program for its files: a filled box with an arrow. It has no part that another
//! file draws, so that the build needs nothing else.

/// The sizes, in pixels, that Windows asks for in the taskbar, in the Start menu and in a
/// folder, at the usual scalings.
pub const SIZES: [u32; 7] = [16, 20, 24, 28, 32, 40, 48];

/// The colour of the box: blue, green and red, as a bitmap has them.
const BOX: [u8; 3] = [0x41, 0x7c, 0x10];

const ARROW: [u8; 3] = [0xff; 3];

/// The picture as Windows keeps it in a program's file: a bitmap with 32 bits for each pixel and
/// the lowest row first, and after it the old mask of one bit for each pixel.
pub fn picture(size: u32) -> Vec<u8> {
    let mask = size.div_ceil(32) * 4 * size;
    let mut bytes = Vec::new();
    for value in [40, size, size * 2] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(32_u16.to_le_bytes());
    for value in [0, size * size * 4 + mask, 0, 0, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    for row in (0..size).rev() {
        for column in 0..size {
            // On a field of 16 by 16, whatever the size is.
            let at = |pixel: u32| (pixel as f32 + 0.5) * 16.0 / size as f32;
            match colour(at(column), at(row)) {
                Some([blue, green, red]) => bytes.extend([blue, green, red, 0xff]),
                None => bytes.extend([0; 4]),
            }
        }
    }
    // Each pixel says itself whether it is clear, so the mask says nothing.
    bytes.extend(std::iter::repeat_n(0, mask as usize));
    bytes
}

fn colour(x: f32, y: f32) -> Option<[u8; 3]> {
    let within = |from: f32, to: f32, value: f32| (from..to).contains(&value);
    let corner = |value: f32| !within(2.0, 14.0, value);
    if !within(0.5, 15.5, x) || !within(0.5, 15.5, y) || (corner(x) && corner(y)) {
        return None;
    }
    let away = (y - 8.0).abs();
    let shaft = within(3.0, 9.0, x) && away < 1.0;
    let head = within(8.0, 13.0, x) && away < 13.0 - x;
    Some(if shaft || head { ARROW } else { BOX })
}
