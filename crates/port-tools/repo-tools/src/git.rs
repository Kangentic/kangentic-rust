//! Asking Git.

use std::path::Path;
use std::process::{Command, Stdio};

/// What Git prints when it is asked in this folder, or none when it fails.
pub fn output(folder: &Path, words: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(words)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let is_good = output.status.success();
    is_good.then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What Git says here, without the space around it.
pub fn answer(words: &[&str]) -> Option<String> {
    output(Path::new("."), words).map(|text| text.trim().to_owned())
}
