//! Reads the folder of program files that a build of setup is to carry, and writes the list
//! of them as code.
//!
//! Only the build script does this, while setup is built. The setup program itself reads no
//! folder of this kind and no environment: what it carries is inside its own file.

#![forbid(unsafe_code)]

use std::ffi::OsStr;
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::Path;

/// A program file to carry must be smaller than this: 32 MiB.
pub const TOO_LARGE: u64 = 32 * 1024 * 1024;

/// Why a folder cannot be what a build of setup carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadError {
    /// What was given is not the full path of a folder.
    NotAFullPath,
    /// The folder is not there, is not a folder, or cannot be listed.
    NotAFolder,
    /// One of the program files is not in the folder.
    Missing(&'static str),
    /// The folder holds something that is not one of the program files, with this name.
    NotOneOfThem(String),
    /// What has the name of a program file is a folder or a link.
    NotAPlainFile(&'static str),
    /// A program file is too large.
    TooLarge(&'static str),
    /// A program file does not begin as a program of Windows does.
    NotAProgram(&'static str),
    /// A program file could not be read.
    CouldNotRead(&'static str),
}

impl fmt::Display for PayloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        const FOLDER: &str = "the folder that CCOMEM_PAYLOAD names";
        match self {
            PayloadError::NotAFullPath => {
                write!(
                    formatter,
                    "CCOMEM_PAYLOAD must be the full path of a folder."
                )
            }
            PayloadError::NotAFolder => {
                write!(
                    formatter,
                    "CCOMEM_PAYLOAD does not name a folder that can be read."
                )
            }
            PayloadError::Missing(name) => {
                write!(
                    formatter,
                    "The folder that CCOMEM_PAYLOAD names holds no {name}."
                )
            }
            PayloadError::NotOneOfThem(name) => write!(
                formatter,
                "The folder that CCOMEM_PAYLOAD names holds {name:?}, which is not one of the \
                 program files. It must hold them and nothing else."
            ),
            PayloadError::NotAPlainFile(name) => {
                write!(formatter, "{name} in {FOLDER} is not a plain file.")
            }
            PayloadError::TooLarge(name) => {
                write!(formatter, "{name} in {FOLDER} is 32 MiB or larger.")
            }
            PayloadError::NotAProgram(name) => write!(
                formatter,
                "{name} in {FOLDER} does not begin with the letters MZ, so it is not a program \
                 for Windows."
            ),
            PayloadError::CouldNotRead(name) => {
                write!(formatter, "{name} in {FOLDER} could not be read.")
            }
        }
    }
}

/// Reads the program files with these names from a folder that holds exactly them. Gives
/// the bytes of each, in the order of the names.
pub fn read(folder: &Path, names: &[&'static str]) -> Result<Vec<Vec<u8>>, PayloadError> {
    read_with_limit(folder, names, TOO_LARGE)
}

/// The same with another size from which on a file is too large.
pub fn read_with_limit(
    folder: &Path,
    names: &[&'static str],
    too_large: u64,
) -> Result<Vec<Vec<u8>>, PayloadError> {
    if !folder.is_absolute() {
        return Err(PayloadError::NotAFullPath);
    }

    // The folder holds nothing but the files with these names, letter for letter.
    let listed = fs::read_dir(folder).map_err(|_| PayloadError::NotAFolder)?;
    let mut found = Vec::new();
    for entry in listed {
        let name = entry.map_err(|_| PayloadError::NotAFolder)?.file_name();
        if !names.iter().any(|wanted| name == OsStr::new(wanted)) {
            return Err(PayloadError::NotOneOfThem(
                name.to_string_lossy().into_owned(),
            ));
        }
        found.push(name);
    }

    let mut files = Vec::new();
    for &name in names {
        if !found.iter().any(|listed| listed == OsStr::new(name)) {
            return Err(PayloadError::Missing(name));
        }
        files.push(read_one(&folder.join(name), name, too_large)?);
    }
    Ok(files)
}

/// Reads one program file: a plain file, smaller than the limit, that begins with "MZ".
fn read_one(path: &Path, name: &'static str, too_large: u64) -> Result<Vec<u8>, PayloadError> {
    let could_not_read = |_| PayloadError::CouldNotRead(name);

    // This does not follow a link, so a link is not a plain file here.
    let about = fs::symlink_metadata(path).map_err(could_not_read)?;
    if !about.is_file() {
        return Err(PayloadError::NotAPlainFile(name));
    }
    if about.len() >= too_large {
        return Err(PayloadError::TooLarge(name));
    }

    // The file may have grown since: no more than the limit is read, and that is too much.
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(could_not_read)?
        .take(too_large)
        .read_to_end(&mut bytes)
        .map_err(could_not_read)?;
    if bytes.len() as u64 >= too_large {
        return Err(PayloadError::TooLarge(name));
    }
    if !bytes.starts_with(b"MZ") {
        return Err(PayloadError::NotAProgram(name));
    }
    Ok(bytes)
}

/// The code that the library takes in as its list of carried files: one entry for each name
/// with the SHA-256 of its file. The bytes themselves are taken from a file with that name
/// beside the code, in the folder that cargo gives a build script for what it makes.
pub fn code(files: &[(&str, [u8; 32])]) -> String {
    if files.is_empty() {
        return "static CARRIED: [Carried; 0] = [];\n".to_string();
    }

    let mut code = format!("static CARRIED: [Carried; {}] = [\n", files.len());
    for (name, sha256) in files {
        let numbers: Vec<String> = sha256.iter().map(u8::to_string).collect();
        // Writing into a String cannot fail.
        let _ = write!(
            code,
            "    Carried {{\n        name: {name:?},\n        bytes: \
             include_bytes!(concat!(env!(\"OUT_DIR\"), {file:?})),\n        sha256: [\n            \
             {numbers},\n        ],\n    }},\n",
            file = format!("/{name}"),
            numbers = numbers.join(", "),
        );
    }
    code.push_str("];\n");
    code
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{code, read, read_with_limit, PayloadError, TOO_LARGE};
    use crate::carried::NAMES;

    /// A new folder under the system's temporary folder. It is removed with all that is in
    /// it when the test ends, also when the test fails.
    struct Folder {
        path: PathBuf,
    }

    impl Folder {
        fn new() -> Folder {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "ccomem-setup-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).expect("a new folder for the test");
            Folder { path }
        }

        /// A folder with three made-up program files in it.
        fn with_three() -> Folder {
            let folder = Folder::new();
            for (name, bytes) in NAMES.iter().zip(made_up()) {
                folder.write(name, &bytes);
            }
            folder
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            fs::write(self.path.join(name), bytes).expect("a file for the test");
        }

        fn remove(&self, name: &str) {
            fs::remove_file(self.path.join(name)).expect("the file is removed");
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Three made-up files that begin as a program of Windows does. They are no programs.
    fn made_up() -> [Vec<u8>; 3] {
        [
            b"MZ, and this is not a program: it is the first made-up file".to_vec(),
            b"MZ".to_vec(),
            (0..3_000_u32)
                .map(|at| {
                    if at < 2 {
                        b"MZ"[at as usize]
                    } else {
                        (at * 7) as u8
                    }
                })
                .collect(),
        ]
    }

    #[test]
    fn the_three_files_are_read_in_their_order() {
        let folder = Folder::with_three();

        let files = read(&folder.path, &NAMES).expect("the three files");

        assert_eq!(files, made_up());
    }

    #[test]
    fn each_missing_file_is_named() {
        for name in NAMES {
            let folder = Folder::with_three();
            folder.remove(name);

            assert_eq!(read(&folder.path, &NAMES), Err(PayloadError::Missing(name)));
        }
        let empty = Folder::new();
        assert_eq!(
            read(&empty.path, &NAMES),
            Err(PayloadError::Missing(NAMES[0]))
        );
    }

    #[test]
    fn anything_else_in_the_folder_is_refused() {
        for other in [
            "ccomem-setup.exe",
            "readme.txt",
            "ccomem.exe.new",
            "ccomem.ex",
            "ccomem",
            ".hidden",
        ] {
            let folder = Folder::with_three();
            folder.write(other, b"MZ");

            assert_eq!(
                read(&folder.path, &NAMES),
                Err(PayloadError::NotOneOfThem(other.to_string()))
            );
        }

        let folder = Folder::with_three();
        fs::create_dir(folder.path.join("more")).expect("a folder in the folder");
        assert_eq!(
            read(&folder.path, &NAMES),
            Err(PayloadError::NotOneOfThem("more".to_string()))
        );
    }

    /// The names are taken letter for letter, also where Windows would not tell a capital
    /// letter from a small one.
    #[test]
    fn a_name_in_capitals_is_not_the_name() {
        let folder = Folder::with_three();
        folder.remove("ccomem.exe");
        folder.write("CCOMEM.EXE", b"MZ");

        assert_eq!(
            read(&folder.path, &NAMES),
            Err(PayloadError::NotOneOfThem("CCOMEM.EXE".to_string()))
        );
    }

    #[test]
    fn a_folder_named_like_a_file_is_refused() {
        let folder = Folder::with_three();
        folder.remove("ccomemw.exe");
        fs::create_dir(folder.path.join("ccomemw.exe")).expect("a folder in the folder");

        assert_eq!(
            read(&folder.path, &NAMES),
            Err(PayloadError::NotAPlainFile("ccomemw.exe"))
        );
    }

    #[test]
    fn a_file_that_is_no_program_is_refused() {
        for bytes in [
            &b""[..],
            b"M",
            b"Z",
            b"ZM",
            b"mz",
            b"Mz",
            b" MZ",
            b"\x7fELF",
            b"#!/bin/sh\n",
            b"\0MZ",
        ] {
            let folder = Folder::with_three();
            folder.write("ccomem-reader.exe", bytes);

            assert_eq!(
                read(&folder.path, &NAMES),
                Err(PayloadError::NotAProgram("ccomem-reader.exe")),
                "{bytes:?}"
            );
        }
    }

    /// With a limit of 100 bytes: a file of 99 is read, and one of 100 or more is not.
    #[test]
    fn a_file_must_be_smaller_than_the_limit() {
        let folder = Folder::with_three();
        let mut bytes = b"MZ".to_vec();
        bytes.resize(99, 7);

        folder.write("ccomem.exe", &bytes);
        folder.write("ccomemw.exe", &bytes);
        let files = read_with_limit(&folder.path, &NAMES, 100).expect("99 bytes are read");
        assert_eq!(files[1], bytes);

        for size in [100, 101, 5_000] {
            bytes.resize(size, 7);
            folder.write("ccomem.exe", &bytes);
            assert_eq!(
                read_with_limit(&folder.path, &NAMES, 100),
                Err(PayloadError::TooLarge("ccomem.exe")),
                "{size} bytes"
            );
        }
    }

    /// The limit that a build uses is 32 MiB. The large file is only given its size here:
    /// nothing is written into it, and it is refused before it is read.
    #[test]
    fn a_file_of_32_mib_is_too_large() {
        assert_eq!(TOO_LARGE, 33_554_432);
        let folder = Folder::with_three();
        folder.write("ccomemw.exe", b"MZ");
        let file = File::options()
            .write(true)
            .open(folder.path.join("ccomemw.exe"))
            .expect("the file is opened");
        file.set_len(TOO_LARGE).expect("the file is made large");
        drop(file);

        assert_eq!(
            read(&folder.path, &NAMES),
            Err(PayloadError::TooLarge("ccomemw.exe"))
        );
    }

    #[test]
    fn what_is_not_a_folder_is_refused() {
        let folder = Folder::with_three();

        assert_eq!(
            read(&folder.path.join("none"), &NAMES),
            Err(PayloadError::NotAFolder)
        );
        assert_eq!(
            read(&folder.path.join("ccomem.exe"), &NAMES),
            Err(PayloadError::NotAFolder)
        );
    }

    /// A build script runs in the folder of its package, so a path that is not a full one
    /// would be read from there. It is refused instead.
    #[test]
    fn a_path_that_is_not_full_is_refused() {
        for path in ["", ".", "..", "payload", "target/payload", "src"] {
            assert_eq!(
                read(Path::new(path), &NAMES),
                Err(PayloadError::NotAFullPath),
                "{path:?}"
            );
        }
    }

    #[test]
    fn each_error_is_a_plain_message() {
        let messages = [
            (
                PayloadError::NotAFullPath,
                "CCOMEM_PAYLOAD must be the full path of a folder.",
            ),
            (
                PayloadError::NotAFolder,
                "CCOMEM_PAYLOAD does not name a folder that can be read.",
            ),
            (
                PayloadError::Missing("ccomem.exe"),
                "The folder that CCOMEM_PAYLOAD names holds no ccomem.exe.",
            ),
            (
                PayloadError::NotOneOfThem("more".to_string()),
                "The folder that CCOMEM_PAYLOAD names holds \"more\", which is not one of the \
                 program files. It must hold them and nothing else.",
            ),
            (
                PayloadError::NotAPlainFile("ccomem.exe"),
                "ccomem.exe in the folder that CCOMEM_PAYLOAD names is not a plain file.",
            ),
            (
                PayloadError::TooLarge("ccomem.exe"),
                "ccomem.exe in the folder that CCOMEM_PAYLOAD names is 32 MiB or larger.",
            ),
            (
                PayloadError::NotAProgram("ccomem.exe"),
                "ccomem.exe in the folder that CCOMEM_PAYLOAD names does not begin with the \
                 letters MZ, so it is not a program for Windows.",
            ),
            (
                PayloadError::CouldNotRead("ccomem.exe"),
                "ccomem.exe in the folder that CCOMEM_PAYLOAD names could not be read.",
            ),
        ];

        for (error, message) in messages {
            assert_eq!(error.to_string(), message);
        }
    }

    /// A name that came from the folder is shown so that nothing in it can break the line.
    #[test]
    fn a_strange_name_cannot_break_the_message() {
        let message = PayloadError::NotOneOfThem("a\nb\"c".to_string()).to_string();

        assert!(message.contains(r#""a\nb\"c""#), "{message}");
        assert_eq!(message.lines().count(), 1);
    }

    #[test]
    fn the_code_for_no_file() {
        assert_eq!(code(&[]), "static CARRIED: [Carried; 0] = [];\n");
    }

    #[test]
    fn the_code_for_two_files() {
        let mut second = [0_u8; 32];
        second[0] = 1;
        second[31] = 255;

        let text = code(&[("alpha.exe", [0; 32]), ("bravo.exe", second)]);

        let expected = [
            "static CARRIED: [Carried; 2] = [",
            "    Carried {",
            "        name: \"alpha.exe\",",
            "        bytes: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/alpha.exe\")),",
            "        sha256: [",
            "            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, \
             0, 0, 0, 0, 0, 0, 0, 0,",
            "        ],",
            "    },",
            "    Carried {",
            "        name: \"bravo.exe\",",
            "        bytes: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/bravo.exe\")),",
            "        sha256: [",
            "            1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, \
             0, 0, 0, 0, 0, 0, 0, 255,",
            "        ],",
            "    },",
            "];",
            "",
        ];
        assert_eq!(text, expected.join("\n"));
    }
}
