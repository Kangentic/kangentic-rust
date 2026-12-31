//! Builds the viewer's page into a folder: `index.html`, `viewer.css` and `viewer.js`.
//!
//! ```text
//! cargo run -p kangentic-artifact-page --example build-page -- <folder>
//! ```
//!
//! `viewer.js` holds the WebAssembly and starts it at once, so `window.__kngViewer` is there before the
//! page's load event. A `.wasm` file beside it would arrive after that.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use wasm_bindgen_cli_support::Bindgen;

const PAGE: &str = "artifact-viewer-page";

/// Compiles the page's program, and returns where it is.
fn compile(crate_folder: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let workspace = crate_folder.join("../../..");
    // Named to cargo too, so what it builds and what is read below are one file wherever this runs.
    let target =
        env::var_os("CARGO_TARGET_DIR").map_or_else(|| workspace.join("target"), PathBuf::from);
    let target = std::path::absolute(target)?;
    let status = Command::new(env!("CARGO"))
        .current_dir(&workspace)
        .args(["build", "--release", "--target", "wasm32-unknown-unknown"])
        .args(["-p", env!("CARGO_PKG_NAME"), "--bin", PAGE])
        .arg("--target-dir")
        .arg(&target)
        // Small before fast: the page does little arithmetic, and is read on every open.
        .args(["--config", "profile.release.opt-level=\"s\""])
        .args(["--config", "profile.release.lto=true"])
        .args(["--config", "profile.release.codegen-units=1"])
        .args(["--config", "profile.release.panic=\"abort\""])
        .status()?;
    if !status.success() {
        return Err("the page did not compile".into());
    }
    Ok(target
        .join("wasm32-unknown-unknown/release")
        .join(format!("{PAGE}.wasm")))
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = env::args_os()
        .nth(1)
        .ok_or("name the folder to build into")?;
    let folder = PathBuf::from(folder);
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let program = compile(crate_folder)?;

    let mut output = Bindgen::new()
        .input_path(program)
        .no_modules(true)?
        .typescript(false)
        .remove_name_section(true)
        .remove_producers_section(true)
        .generate_output()?;
    let bytes = output.wasm_mut().emit_wasm();
    // The browser's own decoder takes 0.1 ms, and going letter by letter 13 ms. An older web view has only `atob`.
    let script = format!(
        "(() => {{\n{}\nconst text = \"{}\";\n\
         const bytes = Uint8Array.fromBase64?.(text) ?? Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0));\n\
         wasm_bindgen.initSync({{ module: bytes }});\n}})();\n",
        output.js(),
        BASE64_STANDARD.encode(&bytes)
    );
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("viewer.js"), &script)?;
    for file in ["index.html", "viewer.css"] {
        fs::copy(crate_folder.join("page").join(file), folder.join(file))?;
    }
    println!(
        "viewer.js: {} KB, {} KB of it WebAssembly",
        script.len() / 1024,
        bytes.len() / 1024
    );
    Ok(())
}
