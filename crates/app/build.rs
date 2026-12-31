//! Gives both programs their manifest: they run with the rights of whoever
//! starts them, and they use version 6 of Windows' common controls, which the
//! window of the notice comes with.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest::embed_manifest(embed_manifest::new_manifest("CCOmem"))?;
    }
    println!("cargo:rerun-if-changed=build.rs");
    Ok(())
}
