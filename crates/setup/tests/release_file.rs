//! Checks on the setup program as it is built for a release: the file that people download.
//!
//! The tests build it themselves, the way a release is built, into a folder of their own
//! under cargo's folder for what tests make. Then they read the file with a small reader of
//! the format of Windows' program files.
//!
//! The built file is started here with two words only: `version`, and `payload` in the one
//! test that is marked `#[ignore]`. Both print and end.

#![cfg(windows)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use ccomem_setup::carried::NAMES;
use ccomem_setup::status::Status;

/// The folder of the whole workspace: two above this package.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the package is two folders deep")
        .to_path_buf()
}

/// Builds the setup program for a release into `folder`, with or without a folder of
/// program files to carry. Gives what cargo said, and where the built file must be.
fn build(folder: &Path, payload: Option<&Path>) -> (Output, PathBuf) {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let mut command = Command::new(cargo);
    command
        .args([
            "build",
            "--release",
            "--locked",
            "--package",
            "ccomem-setup",
        ])
        .args(["--bin", "ccomem-setup", "--target-dir"])
        .arg(folder)
        // The settings in the workspace's `.cargo` folder count for a build that is started
        // inside the workspace.
        .current_dir(workspace())
        // A release is built for the machine it is built on, into the folder named above.
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CCOMEM_PAYLOAD")
        .stdin(Stdio::null());
    if let Some(payload) = payload {
        command.env("CCOMEM_PAYLOAD", payload);
    }
    let output = command.output().expect("cargo starts");
    (output, folder.join("release").join("ccomem-setup.exe"))
}

/// The release file, built once for all the tests here, and read.
fn release_file() -> &'static ProgramFile {
    static FILE: OnceLock<ProgramFile> = OnceLock::new();
    FILE.get_or_init(|| ProgramFile::read(release_path()))
}

/// Where the release file is. It is built when this is first asked.
fn release_path() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("release-file");
        let (output, path) = build(&folder, None);
        assert!(
            output.status.success(),
            "the release build failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        path
    })
}

/// A program file of Windows, read as far as these tests need it.
struct ProgramFile {
    bytes: Vec<u8>,
}

/// One part of a program file: where it is in memory, and where in the file.
struct Section {
    address: usize,
    size_in_memory: usize,
    place_in_file: usize,
    size_in_file: usize,
}

impl ProgramFile {
    fn read(path: &Path) -> ProgramFile {
        let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let file = ProgramFile { bytes };
        assert_eq!(&file.bytes[..2], b"MZ");
        let header = file.header();
        assert_eq!(&file.bytes[header..header + 4], b"PE\0\0");
        file
    }

    fn u16_at(&self, at: usize) -> usize {
        usize::from(u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]]))
    }

    fn u32_at(&self, at: usize) -> usize {
        let four: [u8; 4] = self.bytes[at..at + 4].try_into().expect("four bytes");
        u32::from_le_bytes(four) as usize
    }

    /// Where the header of the newer format begins: the old header says so at 60.
    fn header(&self) -> usize {
        self.u32_at(60)
    }

    /// Where the second part of the header begins, after the mark and the first part.
    fn second_header(&self) -> usize {
        self.header() + 24
    }

    /// Whether this is a program for 64 bits. The header has two layouts.
    fn is_for_64_bits(&self) -> bool {
        match self.u16_at(self.second_header()) {
            0x20b => true,
            0x10b => false,
            other => panic!("an unknown kind of header: {other:#x}"),
        }
    }

    /// 2 for a program with windows and no console of its own, 3 for a console program.
    fn subsystem(&self) -> usize {
        self.u16_at(self.second_header() + 68)
    }

    fn sections(&self) -> Vec<Section> {
        let count = self.u16_at(self.header() + 6);
        let first = self.second_header() + self.u16_at(self.header() + 20);
        (0..count)
            .map(|number| {
                let at = first + number * 40;
                Section {
                    size_in_memory: self.u32_at(at + 8),
                    address: self.u32_at(at + 12),
                    size_in_file: self.u32_at(at + 16),
                    place_in_file: self.u32_at(at + 20),
                }
            })
            .collect()
    }

    /// Where in the file the byte is that is at this address once the program is loaded.
    fn place_of(&self, address: usize) -> usize {
        let section = self
            .sections()
            .into_iter()
            .find(|section| {
                let size = section.size_in_memory.max(section.size_in_file);
                (section.address..section.address + size).contains(&address)
            })
            .unwrap_or_else(|| panic!("no part of the file holds the address {address:#x}"));
        let place = address - section.address + section.place_in_file;
        assert!(place < self.bytes.len());
        place
    }

    /// The address and the size of one of the tables that the header lists.
    fn table(&self, number: usize) -> (usize, usize) {
        let (count_at, tables_at) = if self.is_for_64_bits() {
            (108, 112)
        } else {
            (92, 96)
        };
        if number >= self.u32_at(self.second_header() + count_at) {
            return (0, 0);
        }
        let at = self.second_header() + tables_at + number * 8;
        (self.u32_at(at), self.u32_at(at + 4))
    }

    /// The text that ends with a zero byte at this address.
    fn text_at(&self, address: usize) -> String {
        let from = self.place_of(address);
        let length = self.bytes[from..]
            .iter()
            .position(|byte| *byte == 0)
            .expect("the text ends");
        String::from_utf8(self.bytes[from..from + length].to_vec()).expect("a name is plain text")
    }

    /// Every library that Windows must load before the program starts, in small letters,
    /// each with the names of what the program takes from it.
    fn libraries(&self) -> Vec<(String, Vec<String>)> {
        let (address, size) = self.table(1);
        if size == 0 {
            return Vec::new();
        }
        let width = if self.is_for_64_bits() { 8 } else { 4 };
        let mut libraries = Vec::new();

        // One entry of 20 bytes for each library. An entry of zeros ends the list.
        let mut entry = self.place_of(address);
        while self.bytes[entry..entry + 20].iter().any(|byte| *byte != 0) {
            let name = self.text_at(self.u32_at(entry + 12)).to_lowercase();
            let lookups = match self.u32_at(entry) {
                0 => self.u32_at(entry + 16),
                lookups => lookups,
            };

            // One number for each thing taken. A zero ends the list. With the top bit set
            // the thing is taken by its number, and else by a name that follows two bytes.
            let mut taken = Vec::new();
            let mut lookup = self.place_of(lookups);
            loop {
                let low = self.u32_at(lookup);
                let high = if width == 8 {
                    self.u32_at(lookup + 4)
                } else {
                    0
                };
                let by_number = if width == 8 {
                    high & 0x8000_0000 != 0
                } else {
                    low & 0x8000_0000 != 0
                };
                if low == 0 && high == 0 {
                    break;
                }
                taken.push(if by_number {
                    format!("number {}", low & 0xffff)
                } else {
                    self.text_at(low + 2)
                });
                lookup += width;
            }

            libraries.push((name, taken));
            entry += 20;
        }
        libraries
    }

    /// The size of the table of libraries that are loaded only when they are first used.
    fn size_of_the_late_table(&self) -> usize {
        self.table(13).1
    }

    /// Whether the file holds this text anywhere, in either of the two ways Windows writes
    /// text, whatever the case of its English letters.
    fn holds(&self, text: &str) -> bool {
        holds(&self.bytes, text)
    }

    /// The manifest inside the file, as text.
    fn manifest(&self) -> String {
        let start = find(&self.bytes, b"<assembly").expect("a manifest in the file");
        let end = find(&self.bytes[start..], b"</assembly>").expect("the end of the manifest");
        String::from_utf8(self.bytes[start..start + end + "</assembly>".len()].to_vec())
            .expect("the manifest is text")
    }
}

/// Where `needle` begins in `bytes`, with no regard to the case of letters.
fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

/// Whether `bytes` hold `text` in either of the two ways Windows writes text (UTF-8 and
/// UTF-16), whatever the case of its English letters.
fn holds(bytes: &[u8], text: &str) -> bool {
    assert!(text.len() >= 4, "{text:?} is too short to look for");
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    find(bytes, text.as_bytes()).is_some() || find(bytes, &wide).is_some()
}

/// Whether `bytes` hold this path, whichever of its slashes are written which way. A folder
/// that was named to cargo with `/` comes to this test with `/`, and into the file with `\`.
fn holds_path(bytes: &[u8], path: &str) -> bool {
    let one_kind: Vec<u8> = bytes
        .iter()
        .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
        .collect();
    let path = path.trim_start_matches(r"\\?\").replace('\\', "/");
    // Source text writes a backslash twice.
    holds(&one_kind, &path) || holds(&one_kind, &path.replace('/', "//"))
}

/// The libraries that the program may need to start: Windows takes each of them from its
/// own folder, whatever folder the program is in.
fn is_allowed(library: &str) -> bool {
    [
        "kernel32.dll",
        "ntdll.dll",
        "msvcrt.dll",
        "advapi32.dll",
        "user32.dll",
        // The letters and the picture in a window of CCOmem's own, such as the one of the notice.
        "gdi32.dll",
        "shell32.dll",
        "ole32.dll",
    ]
    .contains(&library)
        || library.starts_with("api-ms-")
}

/// The libraries of Windows for a network. The setup program has no network code.
const NETWORK_LIBRARIES: [&str; 7] = [
    "ws2_32", "winhttp", "wininet", "urlmon", "mswsock", "dnsapi", "iphlpapi",
];

/// The reader itself, tried on a file whose answers are known: this test program. It is a
/// console program, it needs `kernel32.dll` to start, and it holds its own name.
#[test]
fn the_reader_reads_this_test_program() {
    let file = ProgramFile::read(&std::env::current_exe().expect("the path of this program"));

    assert_eq!(file.subsystem(), 3);
    let libraries = file.libraries();
    let kernel = libraries
        .iter()
        .find(|(library, _)| library == "kernel32.dll")
        .expect("kernel32.dll among the libraries");
    assert!(kernel.1.contains(&"GetLastError".to_string()), "{kernel:?}");
    assert!(libraries.iter().all(|(_, taken)| !taken.is_empty()));
    assert!(file.holds("the_reader_reads_this_test_program"));
    // A text that is written backwards here, so that this program does not hold it.
    let absent: String = "margorp siht ni ton si taht txet a".chars().rev().collect();
    assert!(!file.holds(&absent));
}

/// The search finds a text in both ways of writing it, and in any case.
#[test]
fn the_search_finds_both_ways_of_writing() {
    let text = "..X:\\Made-Up\\f\u{f6}lder..";
    let narrow = text.as_bytes().to_vec();
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(wide.len(), 2 * text.chars().count());

    for bytes in [&narrow, &wide] {
        assert!(holds(bytes, "x:\\made-up\\F\u{f6}LDER"));
        assert!(!holds(bytes, "x:\\made-up\\f\u{f6}lders"));
        assert!(!holds(bytes, "x:\\made-up\\folder"));
    }
    assert!(!holds(b"", "anything"));
}

/// A path is found whichever way each of its slashes is written, there and here.
#[test]
fn a_path_is_found_with_either_slash() {
    let wide: Vec<u8> = r"X:/made-up\folder"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let texts = [
        &br"..X:\made-up\folder\part.rs"[..],
        b"..X:/made-up/folder/part.rs",
        br"..X:/made-up\folder/part.rs",
        br"..X:\\made-up\\folder\\part.rs",
        &wide,
    ];
    for bytes in texts {
        for path in [
            r"X:\made-up\folder",
            "X:/made-up/folder",
            r"\\?\X:\made-up/folder",
        ] {
            assert!(holds_path(bytes, path), "{path}");
        }
        assert!(!holds_path(bytes, r"X:\made-up\folders"));
    }
}

#[test]
fn it_is_a_program_without_a_console() {
    assert_eq!(release_file().subsystem(), 2);
}

/// Check 1: the program needs no library to start that Windows could take from the folder
/// the program is in.
#[test]
fn it_needs_only_windows_own_libraries() {
    if !cfg!(target_env = "gnu") {
        println!("skipped: this check is made for the GNU toolchain's way of linking");
        return;
    }
    let libraries = release_file().libraries();

    assert!(
        libraries.iter().any(|(name, _)| name == "kernel32.dll"),
        "{libraries:?}"
    );
    for (library, taken) in &libraries {
        assert!(
            is_allowed(library),
            "{library} is not allowed. The program takes from it: {taken:?}"
        );
    }
    assert_eq!(release_file().size_of_the_late_table(), 0);
}

/// Check 2: the program names no library for a network, neither among those it needs to
/// start nor anywhere else in its file.
#[test]
fn it_names_no_network_library() {
    let file = release_file();

    for (library, taken) in file.libraries() {
        for network in NETWORK_LIBRARIES {
            assert!(
                !library.contains(network),
                "{library} is a network library. The program takes from it: {taken:?}"
            );
        }
    }
    for network in NETWORK_LIBRARIES {
        assert!(!file.holds(network), "the file holds the name {network}");
    }
    // The same search does find a library that the program has.
    assert!(file.holds("kernel32"));
}

/// The program asks Windows to leave its memory out of a report about a crash.
#[test]
fn it_asks_for_no_memory_in_error_reports() {
    let libraries = release_file().libraries();
    let asks = |taken: &Vec<String>| taken.iter().any(|name| name == "WerSetFlags");
    assert!(
        libraries.iter().any(|(_, taken)| asks(taken)),
        "{libraries:?}"
    );
}

/// The paths of the PC that this test runs on, which is the PC that built the file: the
/// workspace, cargo's home, the home of the toolchains, and the home of the person.
fn paths_of_this_pc() -> Vec<String> {
    let home = std::env::var("USERPROFILE").ok();
    let in_home = |name: &str| home.as_ref().map(|home| format!("{home}\\{name}"));
    let mut paths = vec![
        Some(workspace().to_string_lossy().into_owned()),
        home.clone(),
        std::env::var("CARGO_HOME")
            .ok()
            .or_else(|| in_home(".cargo")),
        std::env::var("RUSTUP_HOME")
            .ok()
            .or_else(|| in_home(".rustup")),
        Some(env!("CARGO_TARGET_TMPDIR").to_string()),
    ];
    paths.retain(|path| path.as_ref().is_some_and(|path| path.len() >= 6));
    paths.into_iter().flatten().collect()
}

/// Check 3: the file holds no path of the PC it was built on, with either kind of slash.
#[test]
fn it_holds_no_path_of_the_building_pc() {
    if !cfg!(target_env = "gnu") {
        println!("skipped: this check is made for the GNU toolchain's way of linking");
        return;
    }
    let file = release_file();
    let paths = paths_of_this_pc();
    assert!(paths.len() >= 2, "{paths:?}");

    for path in paths {
        assert!(
            !holds_path(&file.bytes, &path),
            "the file holds a path of this PC"
        );
    }
}

/// Builds a made-up program for a release, with the settings of this repository or with the
/// one that keeps paths out switched off, and gives the bytes of the built file. The program
/// has a message that names a file of its own by its full path. It is never started.
fn made_up_program(folder: &Path, keep_paths_out: bool) -> Vec<u8> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let out = folder.join(if keep_paths_out { "with" } else { "without" });
    let mut command = Command::new(cargo);
    command
        .args(["build", "--release", "--manifest-path"])
        .arg(folder.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&out)
        .current_dir(workspace())
        .env_remove("CARGO_BUILD_TARGET")
        .stdin(Stdio::null());
    if !keep_paths_out {
        command.args(["--config", "profile.release.trim-paths=\"none\""]);
    }
    let output = command.output().expect("cargo starts");
    assert!(
        output.status.success(),
        "the made-up program was not built:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::read(out.join("release").join("made-up.exe")).expect("the made-up program")
}

/// What check 3 rests on: the setting in this repository's `.cargo` folder keeps the paths
/// of the PC out of a program that is built for a release. A made-up program that would
/// hold such a path is built twice: as the repository says, and with that one setting
/// switched off. Only the second holds the path.
#[test]
fn a_release_build_leaves_paths_out() {
    if !cfg!(target_env = "gnu") {
        println!("skipped: this check is made for the GNU toolchain's way of linking");
        return;
    }
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("paths-fixture");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("src")).expect("a folder for the made-up program");
    fs::write(
        folder.join("Cargo.toml"),
        "[package]\nname = \"made-up\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .expect("the made-up package");
    fs::write(
        folder.join("src").join("main.rs"),
        "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/src/part.rs\"));\n\n\
         fn main() {\n    println!(\"{}\", checked(std::env::args().count()));\n}\n",
    )
    .expect("the made-up program");
    fs::write(
        folder.join("src").join("part.rs"),
        "fn checked(count: usize) -> usize {\n    assert!(count < 5, \"a made-up failure\");\n    \
         count\n}\n",
    )
    .expect("the made-up part");
    let path = folder.to_string_lossy();

    let kept_out = made_up_program(&folder, true);
    let switched_off = made_up_program(&folder, false);

    // Both hold the message and the name of the file. Only the second holds where it is.
    for program in [&kept_out, &switched_off] {
        assert!(holds(program, "a made-up failure"));
        assert!(holds(program, "part.rs"));
    }
    assert!(
        holds_path(&switched_off, &path),
        "the made-up program shows nothing"
    );
    assert!(
        !holds_path(&kept_out, &path),
        "the setting does not keep paths out"
    );
    assert!(!holds_path(&kept_out, &workspace().to_string_lossy()));

    let _ = fs::remove_dir_all(&folder);
}

/// Windows itself finds the name, the version and the picture in the file, as somebody sees them
/// who looks for it in a folder.
#[test]
fn windows_reads_its_name_and_its_picture() {
    if !cfg!(all(target_env = "gnu", target_arch = "x86_64")) {
        println!("skipped: only a build for a release has them");
        return;
    }
    let script = "$v = (Get-Item -LiteralPath $env:CCOMEM_TEST_FILE).VersionInfo; \
                  $v.FileDescription + '|' + $v.ProductVersion + '|' + $v.FileMajorPart + \
                  '.' + $v.FileMinorPart + '.' + $v.FileBuildPart; \
                  Add-Type -AssemblyName System.Drawing; \
                  [System.Drawing.Icon]::ExtractAssociatedIcon($env:CCOMEM_TEST_FILE).\
                  ToBitmap().GetPixel(16, 4).Name";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CCOMEM_TEST_FILE", release_path())
        .stdin(Stdio::null())
        .output()
        .expect("PowerShell starts");
    let said = String::from_utf8_lossy(&output.stdout);
    let version = env!("CARGO_PKG_VERSION");
    let said: Vec<&str> = said.lines().collect();
    let name = format!("CCOmem setup|{version}|{version}");
    assert_eq!(said, [name.as_str(), "ff107c41"]);
}

/// The manifest says that the program runs with the rights of the person who starts it, that
/// it is made for Windows 10 and 11, and that its windows come out at the scale of the screen
/// themselves. It says nothing else: it has no part but the ones that say these three things.
#[test]
fn its_manifest_asks_for_nothing_more() {
    let manifest = release_file().manifest();

    assert!(manifest.contains("level=\"asInvoker\""), "{manifest}");
    assert!(manifest.contains("uiAccess=\"false\""), "{manifest}");
    assert_eq!(manifest.matches("<supportedOS").count(), 1, "{manifest}");
    // The mark of Windows 10, which Windows 11 goes by as well.
    assert!(
        manifest.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"),
        "{manifest}"
    );
    assert!(
        manifest.contains(">permonitorv2</dpiAwareness>"),
        "{manifest}"
    );

    // The names of all its parts, each without what stands before a colon.
    let mut parts: Vec<&str> = manifest
        .split('<')
        .skip(1)
        .filter(|part| !part.starts_with('/'))
        .map(|part| {
            let name = part
                .split(|character: char| character.is_whitespace() || "/>".contains(character))
                .next()
                .expect("a name");
            name.rsplit(':').next().expect("a name")
        })
        .collect();
    parts.sort_unstable();
    assert_eq!(
        parts,
        [
            // One says for which Windows the program is made, and one how its windows come out.
            "application",
            "application",
            "assembly",
            "compatibility",
            "dpiAwareness",
            "requestedExecutionLevel",
            "requestedPrivileges",
            "security",
            "supportedOS",
            "trustInfo",
            "windowsSettings",
        ],
        "{manifest}"
    );
    for more in [
        "requireAdministrator",
        "highestAvailable",
        "Common-Controls",
        "longPathAware",
    ] {
        assert!(!manifest.contains(more), "{more} in {manifest}");
    }
}

/// The program starts no command shell and no script, so it does not even hold their names.
/// Rust's own way of starting a program knows how to run a script through the command
/// shell, and the name of the shell in the file would show that this way is in the program.
/// The console without a window that the tests use is not in the file for people either.
#[test]
fn it_holds_no_name_of_a_shell() {
    let file = release_file();

    for name in [
        "cmd.exe",
        "powershell",
        "pwsh",
        "wscript",
        "cscript",
        "rundll32",
    ] {
        assert!(!file.holds(name), "the file holds the name {name}");
    }
    for (library, taken) in file.libraries() {
        for name in ["CreatePseudoConsole", "WinExec", "system"] {
            assert!(
                !taken.iter().any(|function| function.starts_with(name)),
                "the program takes {name} from {library}"
            );
        }
    }
}

/// The file as it is built for people does what the build for the tests does.
#[test]
fn the_release_file_prints_its_version() {
    let output = Command::new(release_path())
        .arg("version")
        .stdin(Stdio::null())
        .output()
        .expect("the release file starts");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("CCOmem setup {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(output.stderr.is_empty());
}

/// A made-up file that begins as a program of Windows does. It is no program.
fn made_up(size: usize, step: usize) -> Vec<u8> {
    let mut bytes = b"MZ".to_vec();
    bytes.extend((2..size).map(|at| (at * step + 3) as u8));
    bytes
}

/// The three made-up files, each with its SHA-256 as another program worked it out.
#[rustfmt::skip]
fn made_up_files() -> [(Vec<u8>, [u8; 32]); 3] {
    [
        (made_up(2, 7), [
            0x9b, 0x8d, 0xb5, 0x10, 0xef, 0x42, 0xb8, 0xed,
            0x54, 0xa3, 0x71, 0x26, 0x36, 0xfd, 0xa5, 0x5a,
            0x4f, 0x8c, 0xfc, 0xd5, 0x49, 0x3e, 0x20, 0xb7,
            0x4a, 0xb0, 0x0c, 0xd4, 0xf3, 0x97, 0x9f, 0x2d,
        ]),
        (made_up(1_000, 7), [
            0xce, 0xa2, 0x97, 0x9a, 0xf2, 0x26, 0xc1, 0x49,
            0x03, 0x11, 0x02, 0x0e, 0x12, 0x1e, 0xc8, 0xa2,
            0x4d, 0x33, 0x0d, 0xa6, 0x28, 0x3c, 0x72, 0x94,
            0x1f, 0x0f, 0xa1, 0xe4, 0x70, 0xae, 0x7c, 0xdd,
        ]),
        (made_up(100_000, 13), [
            0xbd, 0xf0, 0x98, 0x12, 0xdc, 0x83, 0xc9, 0x14,
            0x97, 0x84, 0x22, 0x9f, 0x39, 0xc9, 0x9f, 0xf2,
            0xfb, 0xce, 0x1c, 0xe4, 0x1e, 0xe0, 0x2a, 0xfe,
            0xa6, 0x97, 0x13, 0x43, 0x41, 0xc7, 0x70, 0x8f,
        ]),
    ]
}

/// Starts a built program with `payload` and gives its status and its two outputs.
fn payload_of(program: &Path) -> (Option<i32>, String, String) {
    let output = Command::new(program)
        .arg("payload")
        .stdin(Stdio::null())
        .output()
        .expect("the built program starts");
    (
        output.status.code(),
        String::from_utf8(output.stdout).expect("the output is text"),
        String::from_utf8(output.stderr).expect("the error output is text"),
    )
}

/// Builds the program a second time, into a folder of its own, with a folder of three
/// made-up files to carry, starts it with `payload`, and compares names, sizes and SHA-256.
/// Around that it sees that a build without the folder carries nothing, before and after,
/// and that a folder with anything else in it fails the build with a plain message.
///
/// This builds four times and takes a while, so it runs only when it is asked for:
/// `cargo test -p ccomem-setup --test release_file -- --ignored`.
#[test]
#[ignore = "builds the program four more times; run it with -- --ignored"]
fn a_build_with_three_files_lists_them() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("payload-build");
    let payload = Path::new(env!("CARGO_TARGET_TMPDIR")).join("payload-files");
    let _ = fs::remove_dir_all(&payload);
    fs::create_dir_all(&payload).expect("a folder for the made-up files");
    let files = made_up_files();
    for (name, (bytes, _)) in NAMES.iter().zip(&files) {
        fs::write(payload.join(name), bytes).expect("a made-up file");
    }
    let carries_nothing = (
        Some(i32::from(Status::NoFiles.code())),
        String::new(),
        format!("{}\n", Status::NoFiles.sentence()),
    );

    // Without the variable, the build carries nothing.
    let (output, path) = build(&folder, None);
    assert!(
        output.status.success(),
        "the build failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(payload_of(&path), carries_nothing);
    let size_without = fs::metadata(&path).expect("the built file").len();

    // With it, the build carries the three files, and says so.
    let (output, path) = build(&folder, Some(&payload));
    assert!(
        output.status.success(),
        "the build with three files failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (status, text, error_text) = payload_of(&path);
    assert_eq!((status, error_text.as_str()), (Some(0), ""));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    for ((line, name), (bytes, sha256)) in lines.iter().zip(NAMES).zip(&files) {
        let digits: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            *line,
            format!("{name}: {} bytes, SHA-256 {digits}", bytes.len())
        );
    }
    println!("the build with three made-up files printed:\n{text}");

    // The files are inside the program: it grew by at least their sizes.
    let size_with = fs::metadata(&path).expect("the built file").len();
    let carried: u64 = files.iter().map(|(bytes, _)| bytes.len() as u64).sum();
    assert!(
        size_with >= size_without + carried,
        "{size_without} {size_with}"
    );

    // Anything else in the folder fails the build, and the build says why in plain words.
    fs::write(payload.join("readme.txt"), b"not a program").expect("one file too many");
    let (output, _) = build(&folder, Some(&payload));
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!output.status.success(), "{said}");
    assert!(
        said.contains(
            "The folder that CCOMEM_PAYLOAD names holds \"readme.txt\", which is not one of the \
             program files. It must hold them and nothing else."
        ),
        "{said}"
    );
    println!("a folder with one file too many failed the build, as it must");

    // And without the variable the build carries nothing again.
    let (output, path) = build(&folder, None);
    assert!(output.status.success());
    assert_eq!(payload_of(&path), carries_nothing);

    let _ = fs::remove_dir_all(&payload);
}
