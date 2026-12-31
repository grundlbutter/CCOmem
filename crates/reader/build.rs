//! Puts a manifest into the programs of this crate. It tells Windows two things: to start
//! them with the rights of whoever starts them, never asking for more, and that they are
//! made for Windows 10 and 11, which have one identifier between them.

use embed_manifest::manifest::{ExecutionLevel, SupportedOS};
use embed_manifest::{embed_manifest, empty_manifest};

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return Ok(());
    }
    let manifest = empty_manifest()
        .supported_os(SupportedOS::Windows10..=SupportedOS::Windows10)
        .requested_execution_level(ExecutionLevel::AsInvoker);
    embed_manifest(manifest)?;
    Ok(())
}
