//! What an agent keeps by a project's path, moved along when the project moves.
//!
//! Nothing here deletes data. What cannot be moved stays where it is.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_common::shared::paths::{replace_path_prefix, to_forward_slash};

use crate::disk::{Disk, entries_in_order, names_in_order};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocationPathPair {
    pub old_absolute: String,
    pub new_absolute: String,
}

/// Each folder an agent may keep something for, with where it is now: the project, its worktrees, and those of
/// `more_old_paths` that were inside it. The project has moved already, so its worktrees are read at the new
/// place.
pub fn collect_relocation_pairs(
    disk: &(impl Disk + ?Sized),
    platform: Platform,
    old_project_path: &str,
    new_project_path: &str,
    more_old_paths: &[String],
) -> Vec<RelocationPathPair> {
    let old_root = platform.resolve(&[old_project_path]);
    let new_root = platform.resolve(&[new_project_path]);
    let mut pairs: IndexMap<String, RelocationPathPair> = IndexMap::new();
    let mut add = |old: &str, new: &str| {
        let old_absolute = platform.resolve(&[old]);
        let key = to_forward_slash(&old_absolute);
        let key = if platform.is_windows() {
            key.to_lowercase()
        } else {
            key
        };
        pairs.entry(key).or_insert_with(|| RelocationPathPair {
            old_absolute,
            new_absolute: platform.resolve(&[new]),
        });
    };
    add(&old_root, &new_root);
    let worktrees = [".kangentic", "worktrees"];
    let worktrees_of =
        |root: &str, name: &str| platform.join(&[root, worktrees[0], worktrees[1], name]);
    // Without that folder there is no worktree to add.
    let entries =
        entries_in_order(disk, platform, &worktrees_of(&new_root, "")).unwrap_or_default();
    for (name, _) in entries
        .iter()
        .filter(|(_, kind)| *kind == EntryKind::Directory)
    {
        add(
            &worktrees_of(&old_root, name),
            &worktrees_of(&new_root, name),
        );
    }
    for candidate in more_old_paths {
        if let Some(moved) = replace_path_prefix(candidate, &old_root, &new_root, platform)
            && !moved.is_empty()
        {
            add(candidate, &moved);
        }
    }
    pairs.into_values().collect()
}

/// Moves a folder, or what is in it when `target` is there already. A name that `target` has stays behind.
///
/// # Errors
/// When a folder or an entry cannot be read or moved. What was moved before that stays moved.
pub fn rename_or_merge_directory(
    files: &(impl Files + ?Sized),
    platform: Platform,
    source: &str,
    target: &str,
) -> io::Result<()> {
    if source == target || !files.exists(source) {
        return Ok(());
    }
    if !files.exists(target) {
        return files.rename(source, target);
    }
    for name in names_in_order(files, platform, source)? {
        let target_entry = platform.join(&[target, &name]);
        if !files.exists(&target_entry) {
            files.rename(&platform.join(&[source, &name]), &target_entry)?;
        }
    }
    // It fails while something is left in it, and then it stays.
    let _ = files.remove_directory(source);
    Ok(())
}

/// How [`atomic_write_file_with_backup`] writes.
#[derive(Debug, Clone, Copy)]
pub struct RewriteOptions<'a> {
    /// Keep what was there as `<file>.kangentic-backup`, and write nothing when that fails.
    pub backup: bool,
    /// What a line of the log starts with.
    pub log_tag: &'a str,
}

impl Default for RewriteOptions<'_> {
    fn default() -> Self {
        Self {
            backup: true,
            log_tag: "[RELOCATE]",
        }
    }
}

/// Replaces a file in one step. `false` when it could not, and the file is then as it was.
pub fn atomic_write_file_with_backup(
    files: &(impl Files + ?Sized),
    path: &str,
    contents: &str,
    options: RewriteOptions<'_>,
) -> bool {
    let tag = options.log_tag;
    if options.backup
        && let Err(error) = files.copy(path, &format!("{path}.kangentic-backup"))
    {
        tracing::warn!("{tag} Failed to back up {path}; aborting write: {error}");
        return false;
    }
    let temporary = format!("{path}.kangentic-tmp");
    let written = files
        .write(&temporary, contents.as_bytes())
        .and_then(|()| files.rename(&temporary, path));
    if let Err(error) = written {
        tracing::warn!("{tag} Failed to write {path}: {error}");
        // Often there is none to remove.
        let _ = files.remove_file(&temporary);
        return false;
    }
    true
}

/// Lets one piece of work on a shared file go at a time, in the order they came.
///
/// Work has come once the future of [`Self::run`] is polled, not when it is made. In the original the call alone
/// takes the place, so a caller that starts work and waits for it later spawns it or polls it first.
#[derive(Debug, Default)]
pub struct SerialLock(tokio::sync::Mutex<()>);

impl SerialLock {
    #[must_use]
    pub const fn new() -> Self {
        Self(tokio::sync::Mutex::const_new(()))
    }

    /// Does the work once all work that came before it has ended, however that ended.
    pub async fn run<Work: Future>(&self, work: Work) -> Work::Output {
        let _turn = self.0.lock().await;
        work.await
    }
}
