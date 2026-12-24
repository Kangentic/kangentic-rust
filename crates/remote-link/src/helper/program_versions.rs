//! The versions of the helper program on a host, one folder each beside `run`.

use std::collections::HashSet;

use super::host_files::HostFiles;
use crate::error::RemoteError;
use crate::host_path::{base_name, folder_of, join, resolve};

const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct InstalledProgramVersion {
    pub version: String,
    /// When its install ended, or a relay last started from it.
    pub completed_at_ms: f64,
}

/// The version folder of a program at `<home>/.kangentic/host/<version>/app/host.js`, or `None` for one that
/// is no install.
#[must_use]
pub fn program_directory_of(current_folder: &str, script_path: &str) -> Option<String> {
    let directory = resolve(&resolve(current_folder, folder_of(script_path)), "..");
    (base_name(folder_of(&directory)) == "host").then_some(directory)
}

/// A folder name that is a version: no install in progress, and not the folder the program runs in.
fn is_version(name: &str) -> bool {
    let is_plain = name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-'));
    is_plain && name != "run" && !name.ends_with(".partial") && !name.ends_with(".upload")
}

/// Every complete install, the one longest out of use first.
///
/// # Errors
/// When a folder cannot be read. One that is not there holds nothing.
pub fn list_installed_versions(
    files: &dyn HostFiles,
    root: &str,
) -> Result<Vec<InstalledProgramVersion>, RemoteError> {
    let entries = match files.read_folder(root) {
        Err(error) if error.has_code("ENOENT") => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut found = Vec::new();
    for name in entries
        .into_iter()
        .map(|entry| entry.name)
        .filter(|name| is_version(name))
    {
        match files.facts(&join(&join(root, &name), ".complete")) {
            Ok(marker) => found.push(InstalledProgramVersion {
                version: name,
                completed_at_ms: marker.modified_ms,
            }),
            Err(error) if error.has_code("ENOENT") || error.has_code("ENOTDIR") => {}
            Err(error) => return Err(error),
        }
    }
    found.sort_by(|left, right| left.completed_at_ms.total_cmp(&right.completed_at_ms));
    Ok(found)
}

/// Remove the versions out of use for longer than `older_than_days`, and say which.
///
/// # Errors
/// When a version cannot be listed or removed.
pub fn prune_old_versions(
    files: &dyn HostFiles,
    root: &str,
    keep: &HashSet<String>,
    older_than_days: f64,
    now_ms: f64,
) -> Result<Vec<String>, RemoteError> {
    let cutoff = now_ms - older_than_days * DAY_MS;
    let mut removed = Vec::new();
    for installed in list_installed_versions(files, root)? {
        if keep.contains(&installed.version) || installed.completed_at_ms > cutoff {
            continue;
        }
        files.remove_all(&join(root, &installed.version))?;
        removed.push(installed.version);
    }
    Ok(removed)
}
