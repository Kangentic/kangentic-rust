//! Asking Git.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::ToolError;

/// What Git prints when it is asked in this folder. What it complains about is shown.
pub fn git_says(folder: &Path, words: &[&str]) -> Result<String, ToolError> {
    let ran = Command::new("git")
        .args(words)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output();
    match ran {
        Ok(output) if output.status.success() => {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        _ => Err(ToolError::Program(format!("git {}", words.join(" ")))),
    }
}

/// What Git says here without the space around it, or none when it says no. Its complaint is not shown.
pub fn answer(words: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(words)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    output.status.success().then(|| text.trim().to_owned())
}
