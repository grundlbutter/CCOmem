//! What a program's file says of the program, as an object that the linker takes: its picture,
//! its version and its manifest. The three stand in one object, for the linker of the build may
//! take the first of several only.
//!
//! How Windows wants them is described by Microsoft in "PE Format", in "VS_VERSIONINFO" and in
//! "GRPICONDIR".

/// One of them: its kind, its number, and its bytes.
pub struct Resource {
    pub kind: u32,
    pub number: u32,
    pub bytes: Vec<u8>,
}

/// The kinds, by the numbers that Windows has for them.
const ICON: u32 = 3;
const GROUP_ICON: u32 = 14;
const VERSION: u32 = 16;
const MANIFEST: u32 = 24;

/// English as in the United States. Windows takes what is there when its own language is not.
const LANGUAGE: u32 = 0x409;

/// One picture in several sizes, and the list of them.
pub fn icon(pictures: &[(u32, Vec<u8>)]) -> Vec<Resource> {
    let mut list = Vec::new();
    for value in [0, 1, pictures.len() as u16] {
        list.extend(value.to_le_bytes());
    }
    let mut all = Vec::new();
    for (number, (size, bytes)) in (1..).zip(pictures) {
        list.extend([*size as u8, *size as u8, 0, 0]);
        // One plane, and 32 bits for each pixel.
        list.extend(1_u16.to_le_bytes());
        list.extend(32_u16.to_le_bytes());
        list.extend((bytes.len() as u32).to_le_bytes());
        list.extend((number as u16).to_le_bytes());
        all.push(Resource {
            kind: ICON,
            number,
            bytes: bytes.clone(),
        });
    }
    all.push(Resource {
        kind: GROUP_ICON,
        number: 1,
        bytes: list,
    });
    all
}

pub fn manifest(text: &str) -> Resource {
    Resource {
        kind: MANIFEST,
        number: 1,
        bytes: text.as_bytes().to_vec(),
    }
}

/// The name of the program and its version, as the properties of a file and Windows' Task
/// Manager show them.
pub fn version(name: &str, text: &str, numbers: [u16; 3]) -> Resource {
    let [major, minor, patch] = numbers.map(u32::from);
    let (high, low) = (major << 16 | minor, patch << 16);
    let fixed = [
        0xfeef_04bd, // The mark that Windows looks for.
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3f,
        0,
        0x0004_0004, // For Windows.
        1,           // It is a program.
        0,
        0,
        0,
    ];
    let fixed: Vec<u8> = fixed
        .iter()
        .flat_map(|one: &u32| one.to_le_bytes())
        .collect();
    let said = [
        ("FileDescription", name),
        ("FileVersion", text),
        ("ProductName", name),
        ("ProductVersion", text),
    ];
    let said = said.map(|(key, value)| {
        let value = wide(value);
        let length = value.len() / 2;
        node(key, 1, length, value, &[])
    });
    // The language from above, and 1200 for the two bytes of each letter.
    let table = node("040904b0", 1, 0, Vec::new(), &said);
    let speaks = [0x409_u16, 1200].iter().flat_map(|one| one.to_le_bytes());
    let speaks = node("Translation", 0, 4, speaks.collect(), &[]);
    let inside = [
        node("StringFileInfo", 1, 0, Vec::new(), &[table]),
        node("VarFileInfo", 1, 0, Vec::new(), &[speaks]),
    ];
    Resource {
        kind: VERSION,
        number: 1,
        bytes: node("VS_VERSION_INFO", 0, fixed.len(), fixed, &inside),
    }
}

/// A part of the version: its length, the length of its value, whether that is text, its key,
/// the value, and the parts in it. Each begins at a multiple of four.
fn node(key: &str, text: u16, length: usize, value: Vec<u8>, inside: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![0; 2];
    bytes.extend((length as u16).to_le_bytes());
    bytes.extend(text.to_le_bytes());
    bytes.extend(wide(key));
    fill(&mut bytes, 4);
    bytes.extend(value);
    for one in inside {
        fill(&mut bytes, 4);
        bytes.extend(one);
    }
    let whole = (bytes.len() as u16).to_le_bytes();
    bytes.splice(..2, whole);
    bytes
}

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain(Some(0));
    units.flat_map(u16::to_le_bytes).collect()
}

fn fill(bytes: &mut Vec<u8>, to: usize) {
    bytes.resize(bytes.len().next_multiple_of(to), 0);
}

/// A table of the tree that the resources stand in: how many numbers are in it, and then each
/// with the place of what it leads to.
fn table(bytes: &mut Vec<u8>, rows: &[(u32, u32)]) {
    bytes.extend([0; 14]);
    bytes.extend((rows.len() as u16).to_le_bytes());
    for (number, place) in rows {
        bytes.extend(number.to_le_bytes());
        bytes.extend(place.to_le_bytes());
    }
}

/// What a place begins with that leads to another table and not to an entry.
const TABLE: u32 = 0x8000_0000;

const fn table_length(rows: usize) -> u32 {
    16 + 8 * rows as u32
}

/// The object for 64 bits with all of them.
pub fn object(mut all: Vec<Resource>) -> Vec<u8> {
    // Windows looks for a number as in a book, so they stand in their order.
    all.sort_by_key(|one| (one.kind, one.number));
    let kinds: Vec<&[Resource]> = all.chunk_by(|one, next| one.kind == next.kind).collect();

    // First the kinds, then the numbers of each kind, then the language of each number, then an
    // entry for each, and then the bytes.
    let numbers = table_length(kinds.len());
    let in_kinds: u32 = kinds.iter().map(|kind| table_length(kind.len())).sum();
    let languages = numbers + in_kinds;
    let entries = languages + table_length(1) * all.len() as u32;
    let data = (entries + 16 * all.len() as u32).next_multiple_of(8);

    let mut section = Vec::new();
    let mut place = numbers;
    let mut rows = Vec::new();
    for kind in &kinds {
        let number = kind.first().map_or(0, |one| one.kind);
        rows.push((number, TABLE | place));
        place += table_length(kind.len());
    }
    table(&mut section, &rows);
    let mut language = languages;
    for kind in &kinds {
        let row = |one: &Resource| {
            let place = language;
            language += table_length(1);
            (one.number, TABLE | place)
        };
        let rows: Vec<(u32, u32)> = kind.iter().map(row).collect();
        table(&mut section, &rows);
    }
    for entry in (entries..).step_by(16).take(all.len()) {
        table(&mut section, &[(LANGUAGE, entry)]);
    }
    // The linker adds where the section is in the program to the first number of each entry.
    let mut moved = Vec::new();
    let mut place = data;
    for one in &all {
        moved.push(section.len() as u32);
        let length = one.bytes.len() as u32;
        for value in [place, length, 0, 0] {
            section.extend(value.to_le_bytes());
        }
        place = (place + length).next_multiple_of(8);
    }
    for one in &all {
        fill(&mut section, 8);
        section.extend(&one.bytes);
    }
    fill(&mut section, 8);
    coff(&section, &moved)
}

/// The object file around that one section.
fn coff(section: &[u8], moved: &[u32]) -> Vec<u8> {
    const HEADERS: u32 = 20 + 40;
    const NAME: &[u8; 8] = b".rsrc\0\0\0";
    let length = section.len() as u32;
    let moves = HEADERS + length;
    let symbols = moves + 10 * moved.len() as u32;
    let mut bytes = Vec::new();
    let two = |bytes: &mut Vec<u8>, value: u16| bytes.extend(value.to_le_bytes());
    let four = |bytes: &mut Vec<u8>, value: u32| bytes.extend(value.to_le_bytes());

    two(&mut bytes, 0x8664); // For 64 bits.
    two(&mut bytes, 1);
    for value in [0, symbols, 1, 0] {
        // No time, one symbol, and nothing more.
        four(&mut bytes, value);
    }

    bytes.extend(NAME);
    for value in [0, 0, length, HEADERS, moves, 0] {
        four(&mut bytes, value);
    }
    two(&mut bytes, moved.len() as u16);
    two(&mut bytes, 0);
    // Data that is there from the start and is only read, at a multiple of eight.
    four(&mut bytes, 0x4040_0040);

    bytes.extend(section);
    for place in moved {
        four(&mut bytes, *place);
        four(&mut bytes, 0);
        two(&mut bytes, 3); // The place without the address of the program.
    }

    bytes.extend(NAME);
    four(&mut bytes, 0);
    two(&mut bytes, 1);
    two(&mut bytes, 0);
    bytes.extend([3, 0]); // It is the section itself.
    four(&mut bytes, 4); // No longer names follow.
    bytes
}
