//! The workspace's crates that are not in the page.
//!
//! After a logic edit `dx` 0.7.10 compiles every workspace crate that depends on the edited one, also one
//! that is not in the page. It has no compiler arguments for such a crate, gives up, and patches nothing
//! more until it is started again. So this gives it arguments that compile an empty crate of that name.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use serde::Deserialize;
use serde_json::json;

use crate::error::AppError;

/// Holds the names for the program while it stands in for the compiler, with a comma between them.
pub const NAMES: &str = "KANGENTIC_LIVE_LEFT_OUT";

/// Where `dx` keeps the arguments, one file for each crate. It sets this for the compiler.
const ARGUMENTS_FOLDER: &str = "DX_RUSTC";

/// Is in the output's name of each empty crate, and in no other.
const MARK: &str = "extra-filename=-left-out";

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
}

/// The names of the crates `package` does not use, as the compiler writes them.
pub fn find(cargo: impl Fn() -> Command, package: &str) -> Result<String, AppError> {
    let ask = |arguments: &[&str]| {
        let failed = AppError::io("cannot ask cargo about the workspace");
        let answer = cargo().args(arguments).output().map_err(failed)?;
        if answer.status.success() {
            Ok(String::from_utf8_lossy(&answer.stdout).into_owned())
        } else {
            Err(AppError::ToolFailed { program: "cargo" })
        }
    };
    let members = ask(&["metadata", "--no-deps", "--format-version", "1"])?;
    let used = ask(&[
        "tree",
        "--package",
        package,
        "--target",
        "wasm32-unknown-unknown",
        "--edges",
        "no-dev",
        "--prefix",
        "none",
        "--format",
        "{p}",
    ])?;
    unused(&members, &used)
        .map_err(|error| AppError::io("cargo's answer about the workspace")(io::Error::other(error)))
}

fn unused(metadata: &str, tree: &str) -> Result<String, serde_json::Error> {
    let Metadata { packages } = serde_json::from_str(metadata)?;
    let used: Vec<&str> = tree
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let names = packages
        .iter()
        .map(|package| package.name.as_str())
        .filter(|name| !used.contains(name))
        .map(|name| name.replace('-', "_"));
    Ok(names.collect::<Vec<_>>().join(","))
}

/// Takes away what an earlier run left in `target`. A crate that is in the page by now needs its own
/// arguments, and `dx` asks for them only when there are none.
pub fn forget(target: &Path) -> io::Result<()> {
    let folder = target.join("dx").join(".captured-args");
    if !folder.exists() {
        return Ok(());
    }
    for build in fs::read_dir(folder)? {
        for file in fs::read_dir(build?.path())? {
            let file = file?.path();
            if fs::read_to_string(&file)?.contains(MARK) {
                fs::remove_file(file)?;
            }
        }
    }
    Ok(())
}

/// Called for each compile, and does its work with the one of the page itself, which is the last.
pub fn write_down(arguments: &[OsString], live_folder: &Path) -> io::Result<()> {
    let is_page = arguments
        .windows(2)
        .any(|pair| pair[0] == "--crate-type" && pair[1] == "bin");
    let (Some(folder), Ok(names)) = (std::env::var_os(ARGUMENTS_FOLDER), std::env::var(NAMES)) else {
        return Ok(());
    };
    if !is_page {
        return Ok(());
    }
    let environment: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    write_empty_crates(Path::new(&folder), &names, &environment, live_folder)
}

fn write_empty_crates(
    folder: &Path,
    names: &str,
    environment: &[(String, String)],
    live_folder: &Path,
) -> io::Result<()> {
    let outputs = live_folder.join("left-out");
    fs::create_dir_all(&outputs)?;
    let source = outputs.join("empty.rs");
    fs::write(&source, "#![no_std]\n")?;
    for name in names.split(',').filter(|name| !name.is_empty()) {
        let file = folder.join(format!("{name}.lib.json"));
        // A crate that joined the page since the start has its own arguments by now.
        if file.exists() && !fs::read_to_string(&file)?.contains(MARK) {
            continue;
        }
        let arguments = json!([
            "rustc",
            "--crate-name",
            name,
            "--edition=2024",
            source,
            "--crate-type",
            "lib",
            "--emit=dep-info,metadata,link",
            "--target",
            "wasm32-unknown-unknown",
            "-C",
            MARK,
            "--out-dir",
            outputs,
        ]);
        let text = json!({ "args": arguments, "envs": environment }).to_string();
        fs::write(file, text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_is_left_out_when_the_page_does_not_use_it() {
        let metadata = r#"{ "packages": [
            { "name": "kangentic-app", "version": "0.74.0" },
            { "name": "kangentic-ui-kit" },
            { "name": "kangentic-ui-board" },
            { "name": "kangentic-ui" }
        ] }"#;
        let tree = "kangentic-app v0.74.0 (C:\\repo\\crates\\app)\nkangentic-ui-kit v0.74.0 (C:\\repo\\crates\\ui-kit) (*)\nserde v1.0.0\n";
        assert_eq!(unused(metadata, tree).unwrap(), "kangentic_ui_board,kangentic_ui");
    }

    #[test]
    fn replaces_and_takes_away_its_own_files_only() {
        let target = tempfile::tempdir().unwrap();
        let live = tempfile::tempdir().unwrap();
        let folder = target.path().join("dx").join(".captured-args").join("app-1");
        forget(target.path()).unwrap();
        fs::create_dir_all(&folder).unwrap();
        let real = folder.join("kangentic_ui_kit.lib.json");
        fs::write(&real, r#"{ "args": ["-C", "extra-filename=-12ab"], "envs": [] }"#).unwrap();
        write_empty_crates(&folder, "kangentic_ui_board", &[], live.path()).unwrap();
        write_empty_crates(&folder, "kangentic_ui_kit", &[], live.path()).unwrap();
        let empty = folder.join("kangentic_ui_board.lib.json");
        assert!(empty.exists());
        forget(target.path()).unwrap();
        assert!(real.exists());
        assert!(!empty.exists());
    }
}
