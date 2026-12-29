//! Gives the examples the manifest that Tauri's window needs on Windows. It takes its controls from version 6 of a library, which
//! Windows hands only to a program that asks for it. Without that no example here starts at all.

use std::env;

const CONTROLS: &str = "type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let is = |name: &str, value: &str| env::var(name).is_ok_and(|found| found == value);
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        println!("cargo::rustc-link-arg-examples=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-examples=/MANIFESTDEPENDENCY:{CONTROLS}");
    }
}
