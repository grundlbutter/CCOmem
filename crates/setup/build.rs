//! The build script of the setup program. It does two things. It puts into the program file what
//! Windows reads there: the manifest, the picture, the name and the version. And it makes the
//! list of the program files that this build carries, from the folder that the variable
//! `CCOMEM_PAYLOAD` names while setup is built.

#![forbid(unsafe_code)]

#[path = "src/carried/names.rs"]
mod names;
#[path = "src/carried/payload.rs"]
mod payload;
// The other pictures in it are for the icon beside the clock.
#[allow(dead_code)]
#[path = "../win-ui/src/icon_picture.rs"]
mod icon_picture;
#[path = "../app/build/resources.rs"]
mod resources;
#[path = "src/sha256.rs"]
mod sha256;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use embed_manifest::manifest::{DpiAwareness, ExecutionLevel, SupportedOS};
use embed_manifest::{embed_manifest, empty_manifest};
use icon_picture::{resource, Picture, SIZES};

/// The variable that names the folder with the three program files. It is read here, while
/// setup is built, and nowhere else: the setup program itself reads no environment.
const PAYLOAD: &str = "CCOMEM_PAYLOAD";

fn main() -> ExitCode {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../app/build");
    println!("cargo:rerun-if-changed=../win-ui/src/icon_picture.rs");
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
        let about = |name: &str| env::var(format!("CARGO_CFG_TARGET_{name}"));
        if about("ENV").as_deref() == Ok("gnu") && about("ARCH").as_deref() == Ok("x86_64") {
            describe(&manifest.to_string(), &out)?;
        } else {
            // No release is built with these.
            embed_manifest(manifest)
                .map_err(|error| format!("The manifest could not be made: {error}"))?;
        }
    }

    let carried = match env::var_os(PAYLOAD) {
        Some(folder) => carry(Path::new(&folder), &out)?,
        None => Vec::new(),
    };
    fs::write(out.join("carried.rs"), payload::code(&carried))
        .map_err(|error| format!("The list of carried files could not be written: {error}"))
}

/// The name that Windows shows for the file, in its properties and in the Task Manager.
const NAME: &str = "CCOmem setup";

/// Makes the one object with all that Windows reads in the program file, and has the linker take
/// it. The linker of the build may take the first of several such objects only, so the manifest
/// stands in this one too.
fn describe(manifest: &str, out: &Path) -> Result<(), String> {
    let part = |name: &str| {
        let value = env::var(format!("CARGO_PKG_VERSION_{name}")).ok();
        value
            .and_then(|value| value.parse().ok())
            .ok_or("Cargo named no version.")
    };
    let numbers = [part("MAJOR")?, part("MINOR")?, part("PATCH")?];
    let pictures = SIZES.map(|size| (size, resource(Picture::Sends, size)));
    let mut all = resources::icon(&pictures);
    all.push(resources::version(NAME, env!("CARGO_PKG_VERSION"), numbers));
    all.push(resources::manifest(manifest));
    let file = out.join("resources.o");
    fs::write(&file, resources::object(all))
        .map_err(|error| format!("What Windows reads in the file could not be written: {error}"))?;
    println!("cargo:rustc-link-arg-bins={}", file.display());
    Ok(())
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
