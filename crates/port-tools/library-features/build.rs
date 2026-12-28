//! Does nothing. Cargo reads `[build-dependencies]` only for a crate that has a build script.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
}
