//! Lets the examples open a window on Windows.

use std::env;

const KNOWS_WINDOWS: &str = "examples/knows-windows-10.manifest";
const CONTROLS: &str = "type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let given = |name: &str| env::var(name).unwrap_or_default();
    // The examples open a window of Tauri, which starts on Windows only with this: it takes its
    // controls from version 6 of a library, which Windows hands only to a program that asks for it.
    if given("CARGO_CFG_TARGET_OS") == "windows" && given("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo::rustc-link-arg-examples=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-examples=/MANIFESTDEPENDENCY:{CONTROLS}");
        // Windows makes a see-through window inside another one only for a program that knows Windows 8 or a newer one.
        let folder = given("CARGO_MANIFEST_DIR");
        println!("cargo::rustc-link-arg-examples=/MANIFESTINPUT:{folder}/{KNOWS_WINDOWS}");
        println!("cargo::rerun-if-changed={KNOWS_WINDOWS}");
    }
}
