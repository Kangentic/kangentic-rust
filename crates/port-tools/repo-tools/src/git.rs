//! Asking Git.

use std::process::{Command, Stdio};

/// What Git says, or none when it fails.
pub fn answer(words: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(words)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
