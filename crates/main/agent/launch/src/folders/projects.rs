//! The folders an agent keeps conversations in, one for each project.

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};

use crate::disk::{Disk, entries_in_order, is_confirmed_missing};

/// Every folder that could hold a conversation, links that may lead to one included. `None` when
/// `projects_root` is no folder this user can read.
pub fn list_project_folders(
    disk: &(impl Disk + ?Sized),
    platform: Platform,
    projects_root: &str,
) -> Option<Vec<String>> {
    if disk.stat(projects_root).ok()?.kind != EntryKind::Directory {
        return None;
    }
    // Looking inside a link to a file fails in a way that proves nothing.
    let may_be_folder = |path: &str| {
        disk.stat(path)
            .map_or(true, |stat| stat.kind == EntryKind::Directory)
    };
    let entries = entries_in_order(disk, platform, projects_root)
        .ok()?
        .into_iter();
    let folders = entries.filter_map(|(name, kind)| {
        let path = platform.join(&[projects_root, &name]);
        let is_folder = match kind {
            EntryKind::Directory => true,
            EntryKind::Link => may_be_folder(&path),
            EntryKind::File | EntryKind::Other => false,
        };
        is_folder.then_some(path)
    });
    Some(folders.collect())
}

/// Whether every folder is proven not to hold the file.
pub fn no_folder_holds(
    files: &(impl Files + ?Sized),
    platform: Platform,
    folders: &[String],
    relative_path: &str,
) -> bool {
    folders
        .iter()
        .all(|folder| is_confirmed_missing(files, &platform.join(&[folder, relative_path])))
}
