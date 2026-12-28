//! The folders a task's own processes work in.

use indexmap::IndexSet;

use super::paths::{Files, Platform};
use super::plan::{is_drive_root, normalize_directory};

/// Whether a reap may look inside `directory`: never a whole disk, a whole share or the home folder.
#[must_use]
pub fn is_usable_reap_root(directory: &str, home_directory: &str, platform: Platform) -> bool {
    if !platform.is_absolute(directory) {
        return false;
    }
    let comparable = |path| normalize_directory(path, platform.has_case_insensitive_paths());
    let normalized = comparable(directory);
    !normalized.is_empty()
        && !is_drive_root(&normalized)
        && !is_share_root(&normalized)
        && normalized != comparable(home_directory)
}

/// `//server/share`
fn is_share_root(normalized: &str) -> bool {
    let Some((server, share)) = normalized
        .strip_prefix("//")
        .and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    !server.is_empty() && !share.is_empty() && !share.contains('/')
}

/// The project's and the worktree's folder, each as it is stored and as it really is. A folder that is the
/// home folder in either form is left out.
#[must_use]
pub fn resolve_task_directories(
    project_path: Option<&str>,
    worktree_path: Option<&str>,
    home_directory: &str,
    platform: Platform,
    files: &impl Files,
) -> Vec<String> {
    let comparable = |path: &str| normalize_directory(path, platform.has_case_insensitive_paths());
    let real_path = |path: &str| files.real_path(path).unwrap_or_else(|| path.to_owned());
    let home_forms = [
        comparable(home_directory),
        comparable(&real_path(home_directory)),
    ];
    let mut directories = IndexSet::new();
    for stored in [project_path, worktree_path].into_iter().flatten() {
        if stored.is_empty() {
            continue;
        }
        let forms = [stored.to_owned(), real_path(stored)];
        if !forms
            .iter()
            .any(|form| home_forms.contains(&comparable(form)))
        {
            directories.extend(forms);
        }
    }
    directories
        .into_iter()
        .filter(|directory| is_usable_reap_root(directory, home_directory, platform))
        .collect()
}
