//! Gives both programs what Windows reads in their files: the picture, the
//! name and the version that it shows, and their manifest. With that they run
//! with the rights of whoever starts them, and they use version 6 of Windows'
//! common controls, which the windows of the program come with.

#[path = "build/picture.rs"]
mod picture;
#[path = "build/resources.rs"]
mod resources;

use std::error::Error;
use std::path::PathBuf;

const NAME: &str = "CCOmem";

fn main() -> Result<(), Box<dyn Error>> {
    let about = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}"));
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build");
    if about("OS")? != "windows" {
        return Ok(());
    }
    let manifest = embed_manifest::new_manifest(NAME);
    if about("ENV")? != "gnu" || about("ARCH")? != "x86_64" {
        // No release is built with these. They have the manifest, without which no window opens.
        return Ok(embed_manifest::embed_manifest(manifest)?);
    }
    let number = |part: &str| std::env::var(format!("CARGO_PKG_VERSION_{part}"));
    let numbers = [
        number("MAJOR")?.parse()?,
        number("MINOR")?.parse()?,
        number("PATCH")?.parse()?,
    ];
    let pictures = picture::SIZES.map(|size| (size, picture::picture(size)));
    let mut all = resources::icon(&pictures);
    all.push(resources::version(
        NAME,
        &std::env::var("CARGO_PKG_VERSION")?,
        numbers,
    ));
    all.push(resources::manifest(&manifest.to_string()));
    let folder = std::env::var_os("OUT_DIR").ok_or("no OUT_DIR")?;
    let file = PathBuf::from(folder).join("resources.o");
    std::fs::write(&file, resources::object(all))?;
    println!("cargo:rustc-link-arg-bins={}", file.display());
    Ok(())
}
