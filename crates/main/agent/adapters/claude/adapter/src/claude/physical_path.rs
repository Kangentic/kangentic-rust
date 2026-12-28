//! `physical-path.ts`: a folder's path as a program that runs in it reads it.

use crate::Machine;

/// The path with every link resolved, which is the one Claude files its trust and its conversations under. A folder
/// that is gone resolves through its nearest parent that is there.
///
/// Unchanged on Windows, where Claude takes the path as given, and for a relative path.
#[must_use]
pub fn physical_path(machine: &Machine, path: &str) -> String {
    let platform = machine.platform;
    if platform.is_windows() || !platform.is_absolute(path) {
        return path.to_owned();
    }
    let mut missing = Vec::new();
    let mut existing = path.to_owned();
    loop {
        if let Ok(real) = machine.disk.real_path(&existing) {
            let parts: Vec<&str> = std::iter::once(real.as_str())
                .chain(missing.iter().rev().map(String::as_str))
                .collect();
            return platform.join(&parts);
        }
        let parent = platform.dirname(&existing);
        if parent == existing {
            return path.to_owned();
        }
        missing.push(platform.basename(&existing).to_owned());
        existing = parent;
    }
}
