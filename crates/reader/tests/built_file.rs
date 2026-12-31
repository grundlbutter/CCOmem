//! What is in the built program file: no network code, no path of the PC that it was built
//! on, and a manifest that asks for no more rights.
//!
//! The first two hold for a release build, which is what people get, and the test makes that
//! build itself. A debug build names the folders it was built in, for a debugger. It may also
//! hold parts of Rust's standard library that nothing uses, and those for a network can be
//! among them. A release build leaves out both.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Libraries of Windows with which a program can reach a network.
const NETWORK: [&str; 7] = [
    "ws2_32", "winhttp", "wininet", "urlmon", "mswsock", "dnsapi", "iphlpapi",
];

/// The release build of the program.
fn release() -> &'static [u8] {
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| {
        let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("release-check");
        let cargo = env::var_os("CARGO").expect("Cargo runs the tests");
        let built = Command::new(cargo)
            .args(["build", "--release", "--locked", "--offline", "--jobs", "4"])
            .args(["--package", "ccomem-reader", "--bin", "ccomem-reader"])
            .arg("--target-dir")
            .arg(&target)
            // Not a folder for one machine kind only, whatever the outer build was asked for.
            .env_remove("CARGO_BUILD_TARGET")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{said}");
        fs::read(target.join("release").join("ccomem-reader.exe")).unwrap()
    })
}

fn debug() -> Vec<u8> {
    fs::read(env!("CARGO_BIN_EXE_ccomem-reader")).unwrap()
}

/// A small reader of the format of Windows' program files, as far as the list of imported
/// libraries needs it.
struct Image<'a>(&'a [u8]);

impl Image<'_> {
    fn u16(&self, at: usize) -> usize {
        usize::from(u16::from_le_bytes(self.0[at..at + 2].try_into().unwrap()))
    }

    fn u32(&self, at: usize) -> usize {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap()) as usize
    }

    /// Where in the file the byte is that is at this address, counted from the start of the
    /// image, when the program runs.
    fn in_file(&self, address: usize) -> usize {
        let head = self.u32(0x3C);
        assert_eq!(&self.0[head..head + 4], b"PE\0\0");
        let first = head + 24 + self.u16(head + 20);
        (0..self.u16(head + 6))
            .map(|number| first + number * 40)
            .find_map(|section| {
                let start = self.u32(section + 12);
                let size = self.u32(section + 16);
                let inside = (start..start + size).contains(&address);
                inside.then(|| self.u32(section + 20) + address - start)
            })
            .expect("an address inside a section")
    }

    fn text(&self, address: usize) -> String {
        let bytes = &self.0[self.in_file(address)..];
        let end = bytes.iter().position(|byte| *byte == 0).unwrap();
        String::from_utf8(bytes[..end].to_vec()).unwrap()
    }

    /// The names of the libraries it imports, in small letters.
    fn imports(&self) -> Vec<String> {
        let optional = self.u32(0x3C) + 24;
        assert_eq!(self.u16(optional), 0x20B, "a 64-bit program");
        // The list of imports is the second of the lists, and the list of those that are
        // loaded only when used is the fourteenth. Each has rows that name one library, and
        // ends with an empty row.
        let mut names = Vec::new();
        for (list, row_size, name_at) in [(1, 20, 12), (13, 32, 4)] {
            let start = self.u32(optional + 112 + list * 8);
            if start == 0 {
                continue;
            }
            let mut row = self.in_file(start);
            while self.u32(row + name_at) != 0 {
                names.push(self.text(self.u32(row + name_at)).to_ascii_lowercase());
                row += row_size;
            }
        }
        names
    }
}

fn holds(bytes: &[u8], wanted: &[u8]) -> bool {
    bytes.windows(wanted.len()).any(|part| part == wanted)
}

#[test]
fn it_has_no_network_code() {
    let file = release();
    let imports = Image(file).imports();
    // The list was understood: the program cannot do without this one.
    assert!(imports.contains(&"kernel32.dll".to_string()), "{imports:?}");
    for library in &imports {
        let network = NETWORK.iter().any(|name| library.starts_with(name));
        assert!(!network, "it imports {library}");
    }
    // Nor does it name one, to load it later.
    let small = file.to_ascii_lowercase();
    for name in NETWORK {
        let wide: Vec<u8> = name.bytes().flat_map(|byte| [byte, 0]).collect();
        assert!(!holds(&small, name.as_bytes()), "it names {name}");
        assert!(!holds(&small, &wide), "it names {name}");
    }
    // The search finds what is there.
    assert!(holds(&small, b"kernel32"));
}

/// It asks Windows to leave its memory out of a report about a crash. Only the release build
/// shows that: a debug build may also hold the names of calls that nothing makes.
#[test]
fn it_keeps_memory_out_of_reports() {
    assert!(holds(release(), b"WerSetFlags\0"));
}

/// The folders that a build on this PC knows: the project's, Cargo's own, and the person's.
fn folders() -> Vec<PathBuf> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    let home = env::var_os("USERPROFILE").map(PathBuf::from);
    let cargo = env::var_os("CARGO_HOME").map(PathBuf::from);
    let cargo = cargo.or_else(|| Some(home.as_ref()?.join(".cargo")));
    let known = [project.map(Path::to_path_buf), home, cargo];
    known.into_iter().flatten().collect()
}

/// The first of these folders that is named in the file, in either way of writing text and
/// with either slash.
fn named_in(file: &[u8], folders: &[PathBuf]) -> Option<PathBuf> {
    let small = file.to_ascii_lowercase();
    let named = |folder: &&PathBuf| {
        let text = folder.to_str().unwrap().to_ascii_lowercase();
        [text.replace('/', "\\"), text.replace('\\', "/")]
            .iter()
            .any(|text| {
                let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
                holds(&small, text.as_bytes()) || holds(&small, &wide)
            })
    };
    folders.iter().find(named).cloned()
}

#[test]
fn it_names_no_folder_of_the_pc() {
    let folders = folders();
    assert!(folders.len() == 3, "{folders:?}");
    assert_eq!(named_in(release(), &folders), None);
    // The search finds what is there: a debug build names the project's folder.
    assert!(named_in(&debug(), &folders).is_some());
}

#[test]
fn it_asks_for_no_more_rights() {
    for file in [&debug(), release()] {
        let start = b"<assembly";
        let at = file.windows(start.len()).position(|part| part == start);
        let rest = &file[at.expect("a manifest")..];
        let end = b"</assembly>";
        let len = rest.windows(end.len()).position(|part| part == end);
        let manifest = String::from_utf8(rest[..len.unwrap()].to_vec()).unwrap();
        assert!(manifest.contains("level=\"asInvoker\""), "{manifest}");
        // The one identifier that stands for Windows 10 and for Windows 11.
        assert!(manifest.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"));
        assert_eq!(manifest.matches("<supportedOS").count(), 1, "{manifest}");
        assert!(!manifest.contains("windowsSettings"), "{manifest}");
        assert!(!manifest.contains("<dependency"), "{manifest}");
        let another = file[at.unwrap() + 1..].windows(start.len());
        assert_eq!(another.filter(|part| part == start).count(), 0);
    }
}
