//! The build script of the setup program. It does two things. It puts the program's manifest
//! into the program file. And it makes the list of the program files that this build carries,
//! from the folder that the variable `CCOMEM_PAYLOAD` names while setup is built.

#![forbid(unsafe_code)]

#[path = "src/carried/names.rs"]
mod names;
#[path = "src/carried/payload.rs"]
mod payload;
#[path = "src/sha256.rs"]
mod sha256;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use embed_manifest::manifest::{DpiAwareness, ExecutionLevel, SupportedOS};
use embed_manifest::{embed_manifest, empty_manifest};

/// The variable that names the folder with the three program files. It is read here, while
/// setup is built, and nowhere else: the setup program itself reads no environment.
const PAYLOAD: &str = "CCOMEM_PAYLOAD";

fn main() -> ExitCode {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={PAYLOAD}");

    match build() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Does the two things, or says in a plain message why the build cannot go on.
fn build() -> Result<(), String> {
    let out = env::var_os("OUT_DIR").ok_or("Cargo named no folder for what a build makes.")?;
    let out = PathBuf::from(out);

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // The whole manifest: the program runs with the rights of the person who starts it,
        // it is made for Windows 10 and 11, and its windows come out at the scale of the screen
        // themselves. Without the last one Windows stretches them, and the text is blurred.
        let manifest = empty_manifest()
            .supported_os(SupportedOS::Windows10..=SupportedOS::Windows10)
            .dpi_awareness(DpiAwareness::PerMonitorV2Only)
            .requested_execution_level(ExecutionLevel::AsInvoker);
        embed_manifest(manifest)
            .map_err(|error| format!("The manifest of the program could not be made: {error}"))?;
    }

    let carried = match env::var_os(PAYLOAD) {
        Some(folder) => carry(Path::new(&folder), &out)?,
        None => Vec::new(),
    };
    fs::write(out.join("carried.rs"), payload::code(&carried))
        .map_err(|error| format!("The list of carried files could not be written: {error}"))
}

/// Reads the three program files, puts a copy of each beside the list for the library to
/// take in, and gives each name with the SHA-256 of what was read.
fn carry(folder: &Path, out: &Path) -> Result<Vec<(&'static str, [u8; 32])>, String> {
    println!("cargo:rerun-if-changed={}", folder.display());

    let files = payload::read(folder, &names::NAMES).map_err(|error| error.to_string())?;
    let mut carried = Vec::new();
    for (name, bytes) in names::NAMES.into_iter().zip(files) {
        let mut sha256 = sha256::Sha256::new();
        sha256.update(&bytes);
        fs::write(out.join(name), &bytes)
            .map_err(|error| format!("A copy of {name} could not be written: {error}"))?;
        carried.push((name, sha256.finish()));
    }
    Ok(carried)
}
