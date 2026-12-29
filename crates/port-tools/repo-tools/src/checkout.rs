//! The checkout a command works on, and what Cargo says of it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::error::{ToolError, of_file, of_json};

/// The root of the checkout that the current folder is in.
pub fn root() -> Result<PathBuf, ToolError> {
    let here = std::env::current_dir().map_err(of_file(Path::new(".")))?;
    let mut above = here.ancestors();
    let found = above.find(|folder| folder.join("crates/port-tools/repo-tools").is_dir());
    found
        .map(Path::to_path_buf)
        .ok_or_else(|| ToolError::Refused("run it in a checkout of this repo".into()))
}

/// What a program prints, or an error when it fails. What it complains about is shown.
pub fn output(folder: &Path, program: &str, words: &[&str]) -> Result<Vec<u8>, ToolError> {
    let failed = || ToolError::Program(format!("{program} {}", words.join(" ")));
    let mut command = Command::new(program);
    command.args(words).current_dir(folder);
    let ran = command
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output();
    let output = ran.map_err(|_| failed())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(failed())
    }
}

/// All packages of a workspace, those from outside included. `more` goes to `cargo metadata`.
pub fn metadata(folder: &Path, more: &[&str]) -> Result<Value, ToolError> {
    let words = [&["metadata", "--format-version", "1"], more].concat();
    let answer = output(folder, "cargo", &words)?;
    serde_json::from_slice(&answer).map_err(of_json(&folder.join("Cargo.toml")))
}
