//! Makes sure the stylesheet exists, so a check or a test compiles before Tailwind ever ran.

use std::path::Path;
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    let folder = env::var("CARGO_MANIFEST_DIR").map_err(io::Error::other)?;
    let built = Path::new(&folder).join("styles").join("built.css");
    if !built.exists() {
        fs::write(built, "")?;
    }
    Ok(())
}
