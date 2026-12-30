//! Lets the helper find Chromium's library in its own folder on Linux, links it on Windows, and stops when Chromium's files are
//! not the ones that `chromium.json` names. Without that, the `cef` crate gets the older ones it was made for by itself.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs};

use serde_json::Value;

const PIN: &str = "chromium.json";
const LOCK: &str = "../../../../Cargo.lock";
const KNOWS_WINDOWS: &str = "examples/knows-windows-10.manifest";
const CONTROLS: &str = "type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={PIN}");
    println!("cargo::rerun-if-env-changed=CEF_PATH");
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
    // `types-only` links nothing.
    if given("CARGO_FEATURE_ENGINE").is_empty() || !given("CARGO_FEATURE_TYPES_ONLY").is_empty() {
        return;
    }
    let system = given("CARGO_CFG_TARGET_OS");
    if system == "linux" {
        println!("cargo::rustc-link-arg-bin=kangentic-chromium=-Wl,-rpath,$ORIGIN");
    }
    let is_windows = system == "windows";
    let system = format!("{system}_{}", given("CARGO_CFG_TARGET_ARCH"));
    match check(&system, Path::new(&given("CEF_PATH"))) {
        Ok(folder) if is_windows => {
            println!("cargo::rustc-link-search=native={}", folder.display());
            println!("cargo::rustc-link-lib=dylib=libcef");
        }
        Ok(_) => {}
        Err(why) => println!(
            "cargo::error={why}. Run: node scripts/port-chromium.mjs get {system}, and set CEF_PATH to what it prints"
        ),
    }
}

/// The folder of the files for this system, when they have the checksum of `chromium.json`.
fn check(system: &str, folder: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let pin: Value = serde_json::from_str(&fs::read_to_string(PIN)?)?;
    let wanted = pin["archives"][system]["sha1"]
        .as_str()
        .ok_or_else(|| format!("{PIN} has no Chromium for {system}"))?;
    if folder.as_os_str().is_empty() {
        return Err("CEF_PATH names no folder with Chromium".into());
    }
    println!("cargo::rerun-if-changed={LOCK}");
    let lock = fs::read_to_string(LOCK)?;
    let version = version_in(&lock).ok_or("Cargo.lock names no version of the framework")?;
    let files = folder.join(version).join(format!("cef_{system}"));
    let record = files.join("archive.json");
    println!("cargo::rerun-if-changed={}", record.display());
    let text =
        fs::read_to_string(&record).map_err(|error| format!("{}: {error}", record.display()))?;
    let found: Value = serde_json::from_str(&text)?;
    if found["sha1"].as_str() != Some(wanted) {
        let version = pin["version"].as_str().unwrap_or_default();
        return Err(format!("{} is not of {version}", record.display()).into());
    }
    Ok(files)
}

/// The framework the `cef` crate was made for, which stands behind the `+` of its version and names the folder.
fn version_in(lock: &str) -> Option<&str> {
    let mut lines = lock.lines().skip_while(|line| *line != r#"name = "cef""#);
    let version = lines.nth(1)?.strip_prefix(r#"version = ""#)?;
    Some(version.strip_suffix('"')?.split_once('+')?.1)
}
