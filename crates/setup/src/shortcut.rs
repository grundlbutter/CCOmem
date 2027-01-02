//! The entry of CCOmem in Windows' Start menu, as the bytes of its file `CCOmem.lnk`.
//!
//! The file is made here, byte by byte, and Windows is asked for nothing: the parts of Windows
//! that make such a file would have to be loaded into the process with administrator rights.
//! What the bytes mean is written down by Microsoft in "[MS-SHLLINK]: Shell Link (.LNK) Binary
//! File Format". The file holds three things and no more: a head of a fixed size, the program it
//! leads to, by its full path, and the one word that the program is started with.
//!
//! What such a file could hold as well is left out on purpose: a name of Windows' environment,
//! which whoever starts it could fill with something else, a folder to start in, and what Windows
//! looks for a moved program with. So the entry leads to this one file in the program folder, where
//! only administrators can write, or to nothing.

#![forbid(unsafe_code)]

use crate::names::FolderPath;

/// The size of the head, which is also its first number.
const HEAD: u32 = 76;

/// The mark of this kind of file, which Windows also knows its own part for it by.
const MARK: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

/// What the file holds, and what Windows is to leave alone.
///
/// - 0x1: the way to the program, folder by folder.
/// - 0x20: the words that the program is started with.
/// - 0x80: these words are in UTF-16.
/// - 0x100: no other note of where the program is. Windows is to read none and to add none.
/// - 0x4_0000, 0x10_0000 and 0x20_0000: a program that is not in its place any more is not looked
///   for anywhere else, neither by the number of its file nor by the name of a known folder.
const HOLDS: u32 = 0x1 | 0x20 | 0x80 | 0x100 | 0x4_0000 | 0x10_0000 | 0x20_0000;

/// An ordinary window.
const SHOWN: u32 = 1;

/// The first step of every way: the list of this PC's drives.
const THIS_PC: [u8; 18] = [
    0x1F, 0x50, 0xE0, 0x4F, 0xD0, 0x20, 0xEA, 0x3A, 0x69, 0x10, 0xA2, 0xD8, 0x08, 0x00, 0x2B, 0x30,
    0x30, 0x9D,
];

/// The kinds of the steps after it.
const DRIVE: u8 = 0x2F;
const FOLDER: u8 = 0x31;
const FILE: u8 = 0x32;

/// What Windows notes of a folder and of a file.
const IS_FOLDER: u16 = 0x10;
const IS_FILE: u16 = 0x20;

/// The bytes of a file that starts the program `file` in `folder` with one word.
///
/// `None` when the path is not plain English text: the names stand in the file in Windows' older
/// way of writing text, in which every other letter means something else from PC to PC. `None` also
/// for a name that is not the one of a file in the folder, and for a word that is not one of plain
/// small letters.
pub fn shortcut(folder: &FolderPath, file: &str, word: &str) -> Option<Vec<u8>> {
    let is_word = !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase());
    let whole = format!("{}\\{file}", folder.as_str());
    // What a folder's path may be, a file's path may be too.
    let is_name = !file.is_empty() && !file.contains('\\');
    if !is_word || !is_name || !whole.is_ascii() || FolderPath::new(&whole).is_none() {
        return None;
    }

    let mut bytes = Vec::new();
    bytes.extend(HEAD.to_le_bytes());
    bytes.extend(MARK);
    bytes.extend(HOLDS.to_le_bytes());
    // What the program's file is marked with, its three times and its size. Zero is "not noted".
    bytes.extend([0; 4 + 3 * 8 + 4]);
    // The first picture in the program's file.
    bytes.extend([0; 4]);
    bytes.extend(SHOWN.to_le_bytes());
    // No key for it, and ten bytes that are always zero.
    bytes.extend([0; 2 + 10]);

    let way = way_to(&whole)?;
    bytes.extend(u16::try_from(way.len()).ok()?.to_le_bytes());
    bytes.extend(way);

    // The word, with the count of its letters in front.
    bytes.extend(u16::try_from(word.len()).ok()?.to_le_bytes());
    bytes.extend(word.encode_utf16().flat_map(u16::to_le_bytes));

    // The end: no further part.
    bytes.extend([0; 4]);
    Some(bytes)
}

/// The way from the list of drives to a file, as Windows' shell writes it: the drive, each folder
/// and the file, and an empty step at the end.
fn way_to(path: &str) -> Option<Vec<u8>> {
    let names: Vec<&str> = path.split('\\').collect();
    let [drive, folders @ .., file] = names.as_slice() else {
        return None;
    };

    let mut way = step(&THIS_PC)?;
    // `X:\`, in a place of 22 bytes.
    let mut root = vec![DRIVE];
    root.extend(drive.bytes());
    root.push(b'\\');
    root.resize(1 + 22, 0);
    way.extend(step(&root)?);
    for folder in folders {
        way.extend(step(&named(FOLDER, IS_FOLDER, folder))?);
    }
    way.extend(step(&named(FILE, IS_FILE, file))?);
    way.extend([0; 2]);
    Some(way)
}

/// One step: its size, with the two bytes of the size itself, and what it holds.
fn step(holds: &[u8]) -> Option<Vec<u8>> {
    let size = u16::try_from(holds.len() + 2).ok()?;
    Some([&size.to_le_bytes(), holds].concat())
}

/// A folder or a file in the one before it, by its name.
fn named(kind: u8, marked: u16, name: &str) -> Vec<u8> {
    let mut bytes = vec![kind, 0];
    // Its size and its time. Zero is "not noted".
    bytes.extend([0; 4 + 4]);
    bytes.extend(marked.to_le_bytes());
    bytes.extend(name.bytes());
    // A zero ends the name, and a second one fills it up to an even length.
    bytes.push(0);
    if bytes.len() % 2 == 1 {
        bytes.push(0);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::shortcut;
    use crate::names::FolderPath;

    fn folder(path: &str) -> FolderPath {
        FolderPath::new(path).expect("a full path")
    }

    /// The whole file for a short path, written out. `tests/shortcut.rs` has Windows read one.
    #[test]
    #[rustfmt::skip]
    fn the_whole_file() {
        let made = shortcut(&folder(r"X:\Ab"), "c.exe", "show").expect("a file");

        let expected: Vec<u8> = [
            // The head: its size, the mark, what the file holds, nothing noted, a plain window.
            &[0x4C, 0, 0, 0][..],
            &[0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46],
            &[0xA1, 0x01, 0x34, 0x00],
            &[0; 36],
            &[1, 0, 0, 0],
            &[0; 12],
            // The way: 20 + 25 + 18 + 20 + 2 bytes.
            &[85, 0],
            &[20, 0, 0x1F, 0x50, 0xE0, 0x4F, 0xD0, 0x20, 0xEA, 0x3A],
            &[0x69, 0x10, 0xA2, 0xD8, 0x08, 0x00, 0x2B, 0x30, 0x30, 0x9D],
            &[25, 0, 0x2F, b'X', b':', b'\\'], &[0; 19],
            &[18, 0, 0x31, 0], &[0; 8], &[0x10, 0, b'A', b'b', 0, 0],
            &[20, 0, 0x32, 0], &[0; 8], &[0x20, 0, b'c', b'.', b'e', b'x', b'e', 0],
            &[0, 0],
            // The word.
            &[4, 0, b's', 0, b'h', 0, b'o', 0, b'w', 0],
            &[0, 0, 0, 0],
        ].concat();
        assert_eq!(made, expected);
    }

    /// A file that Windows cannot read on every PC is not made.
    #[test]
    fn only_a_plain_path_and_a_plain_word() {
        let good = folder(r"X:\Program Files\CCOmem");
        assert!(shortcut(&good, "ccomemw.exe", "show").is_some());

        let other_letters = folder("X:\\Programme\u{e4}\\CCOmem");
        assert_eq!(shortcut(&other_letters, "ccomemw.exe", "show"), None);
        for file in [
            "",
            ".",
            "..",
            "a\\b.exe",
            "..\\b.exe",
            "a/b.exe",
            "a\"b.exe",
            "%a%\n",
            "\u{e4}.exe",
        ] {
            assert_eq!(shortcut(&good, file, "show"), None, "{file:?}");
        }
        for word in ["", "two words", "Show", "-x", "\"", "sh\u{f6}w", "a\0"] {
            assert_eq!(shortcut(&good, "ccomemw.exe", word), None, "{word:?}");
        }
    }
}
