//! The workspace's crates that are not in the page.
//!
//! After a logic edit `dx` 0.7.10 compiles every workspace crate that depends on the edited one, also one
//! that is not in the page. It has no compiler arguments for such a crate, gives up, and patches nothing
//! more until it is started again. So this gives it arguments that compile an empty crate of that name.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::json;

use crate::error::AppError;

/// Holds the names for the program while it stands in for the compiler, with a comma between them.
pub const NAMES: &str = "KANGENTIC_LIVE_LEFT_OUT";

/// Where `dx` keeps the arguments, one file for each crate. It sets this for the compiler.
const ARGUMENTS_FOLDER: &str = "DX_RUSTC";

/// Is in the output's name of each empty crate, and in no other.
pub const MARK: &str = "extra-filename=-left-out";

/// How `dx` ends the name of a library's file.
pub const ENDING: &str = ".lib.json";

/// What cargo says about the workspace.
#[derive(Deserialize)]
pub struct Workspace {
    packages: Vec<Package>,
    /// Where it builds. A person can set another place than `target`.
    #[serde(rename = "target_directory")]
    pub target: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    name: String,
}

fn ask(mut cargo: Command, arguments: &[&str]) -> Result<String, AppError> {
    let failed = AppError::io("cannot ask cargo about the workspace");
    let answer = cargo.args(arguments).output().map_err(failed)?;
    if answer.status.success() {
        Ok(String::from_utf8_lossy(&answer.stdout).into_owned())
    } else {
        Err(AppError::ToolFailed { program: "cargo" })
    }
}

pub fn workspace(cargo: Command) -> Result<Workspace, AppError> {
    let answer = ask(cargo, &["metadata", "--no-deps", "--format-version", "1"])?;
    serde_json::from_str(&answer).map_err(|error| {
        AppError::io("cargo's answer about the workspace")(io::Error::other(error))
    })
}

/// The names of the crates `package` does not use with these features, as the compiler writes them.
pub fn find(
    cargo: Command,
    workspace: &Workspace,
    package: &str,
    features: &[&str],
) -> Result<String, AppError> {
    let mut arguments = vec![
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
    ];
    arguments.extend(features);
    Ok(unused(workspace, &ask(cargo, &arguments)?))
}

fn unused(Workspace { packages, .. }: &Workspace, tree: &str) -> String {
    let used: Vec<&str> = tree
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let names = packages
        .iter()
        .map(|package| package.name.as_str())
        .filter(|name| !used.contains(name))
        .map(|name| name.replace('-', "_"));
    names.collect::<Vec<_>>().join(",")
}

/// Takes away what an earlier run left in `target`: every empty crate, and the arguments of a crate that is
/// in `names` and was in the page then. A crate that is in the page by now needs its own arguments, and `dx`
/// asks for them only when there are none.
pub fn forget(target: &Path, names: &str) -> io::Result<()> {
    let folder = target.join("dx").join(".captured-args");
    if !folder.exists() {
        return Ok(());
    }
    let left_out: Vec<String> = names.split(',').map(file_of).collect();
    for build in fs::read_dir(folder)? {
        let build = build?.path();
        if !build.is_dir() {
            continue;
        }
        for file in fs::read_dir(build)? {
            let file = file?.path();
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let is_old =
                || Ok::<_, io::Error>(String::from_utf8_lossy(&fs::read(&file)?).contains(MARK));
            if name.ends_with(ENDING)
                && (left_out.iter().any(|known| **known == *name) || is_old()?)
            {
                fs::remove_file(&file)?;
            }
        }
    }
    Ok(())
}

fn file_of(name: &str) -> String {
    format!("{name}{ENDING}")
}

/// In the live folder. Says where `dx` keeps the arguments, because it does not say so when it asks for a patch.
const KEPT: &str = "kept-arguments.txt";

/// The folder with a file of arguments for each crate of the page `dx` serves now.
pub fn kept_folder(live_folder: &Path) -> Option<PathBuf> {
    fs::read_to_string(live_folder.join(KEPT))
        .ok()
        .map(PathBuf::from)
}

/// Called for each compile, and does its work with the one of the page itself, which is the last.
pub fn write_down(arguments: &[OsString], live_folder: &Path) -> io::Result<()> {
    let is_page = arguments
        .windows(2)
        .any(|pair| pair[0] == "--crate-type" && pair[1] == "bin");
    let (Some(folder), Ok(names)) = (std::env::var_os(ARGUMENTS_FOLDER), std::env::var(NAMES))
    else {
        return Ok(());
    };
    if !is_page {
        return Ok(());
    }
    fs::write(live_folder.join(KEPT), folder.to_string_lossy().as_bytes())?;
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
    write_if_other(&source, "#![no_std]\n")?;
    for name in names.split(',').filter(|name| !name.is_empty()) {
        let file = folder.join(file_of(name));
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
        write_if_other(&file, &text)?;
    }
    Ok(())
}

/// A file with a new time counts as changed, and this is called for each patch too. Then every empty crate would be compiled again.
fn write_if_other(file: &Path, text: &str) -> io::Result<()> {
    if fs::read(file).is_ok_and(|before| before == text.as_bytes()) {
        return Ok(());
    }
    fs::write(file, text)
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
        ], "target_directory": "C:/repo/target" }"#;
        let workspace: Workspace = serde_json::from_str(metadata).unwrap();
        let tree = "kangentic-app v0.74.0 (C:\\repo\\crates\\app)\nkangentic-ui-kit v0.74.0 (C:\\repo\\crates\\renderer\\kit) (*)\nserde v1.0.0\n";
        assert_eq!(unused(&workspace, tree), "kangentic_ui_board,kangentic_ui");
    }

    #[test]
    fn a_patch_leaves_the_empty_crates_as_they_are() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("left-out").join("empty.rs");
        let write = || write_empty_crates(folder.path(), "one", &[], folder.path()).unwrap();
        write();
        let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(9);
        let file = fs::File::options().write(true).open(&source).unwrap();
        file.set_modified(long_ago).unwrap();
        write();
        assert_eq!(fs::metadata(&source).unwrap().modified().unwrap(), long_ago);
        fs::write(&source, "something else").unwrap();
        write();
        assert_eq!(fs::read_to_string(&source).unwrap(), "#![no_std]\n");
    }

    #[test]
    fn replaces_and_takes_away_its_own_files_only() {
        let target = tempfile::tempdir().unwrap();
        let live = tempfile::tempdir().unwrap();
        let folder = target
            .path()
            .join("dx")
            .join(".captured-args")
            .join("app-1");
        forget(target.path(), "").unwrap();
        fs::create_dir_all(&folder).unwrap();
        let strays = [folder.join("notes.txt"), folder.with_file_name("stray")];
        strays
            .iter()
            .for_each(|stray| fs::write(stray, MARK).unwrap());
        let real = folder.join("kangentic_ui_kit.lib.json");
        fs::write(
            &real,
            r#"{ "args": ["-C", "extra-filename=-12ab"], "envs": [] }"#,
        )
        .unwrap();
        write_empty_crates(&folder, "kangentic_ui_board", &[], live.path()).unwrap();
        write_empty_crates(&folder, "kangentic_ui_kit", &[], live.path()).unwrap();
        let empty = folder.join("kangentic_ui_board.lib.json");
        assert!(empty.exists());
        forget(target.path(), "kangentic_ui_board").unwrap();
        assert!(real.exists());
        assert!(!empty.exists());
        assert!(strays.iter().all(|stray| stray.exists()));
        forget(target.path(), "kangentic_ui_board,kangentic_ui_kit").unwrap();
        assert!(!real.exists(), "it left the page");
    }
}
