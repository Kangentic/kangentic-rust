//! The folders the app makes and removes again: a task's worktree, and the project of a preview.

use std::collections::HashMap;

use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::paths::to_forward_slash;

use crate::disk::is_confirmed_missing;
use crate::js::Pattern;

static MADE_FOLDER: Pattern = Pattern::with_flags(
    r"\/\.kangentic\/(?:worktrees|data\/preview-projects)\/[^/]+",
    "i",
);
static PREVIEW_PROJECT: Pattern =
    Pattern::with_flags(r"^.*?\/\.kangentic\/data\/preview-projects\/[^/]+", "i");

/// Whether the app made this folder, or one above it. An agent's entry for any other folder is the user's.
#[must_use]
pub fn is_kangentic_made_folder(folder: &str) -> bool {
    MADE_FOLDER.matches(&to_forward_slash(folder))
}

/// The project of a preview that holds this folder, with forward slashes.
#[must_use]
pub fn preview_project_root(folder: &str) -> Option<String> {
    let folder = to_forward_slash(folder);
    PREVIEW_PROJECT
        .find(&folder)
        .map(|found| folder[found.range()].to_owned())
}

/// The project whose `.kangentic` folder holds this one, as the path writes it.
#[must_use]
pub fn kangentic_made_folder_owner(folder: &str) -> Option<&str> {
    MADE_FOLDER
        .find(&to_forward_slash(folder))
        .map(|found| &folder[..found.start()])
}

/// Whether a folder is there. One that cannot be asked about counts as there.
pub fn folder_exists(files: &(impl Files + ?Sized), folder: &str) -> bool {
    !is_confirmed_missing(files, folder)
}

/// The folders the app made that are gone, while the project that held them is there. Without the project
/// its drive may only be unplugged.
pub fn gone_kangentic_made_folders<'a>(
    folders: impl IntoIterator<Item = &'a str>,
    mut exists: impl FnMut(&str) -> bool,
) -> Vec<&'a str> {
    let mut owner_is_there: HashMap<&str, bool> = HashMap::new();
    let mut gone = Vec::new();
    for folder in folders {
        if exists(folder) {
            continue;
        }
        let Some(owner) = kangentic_made_folder_owner(folder) else {
            continue;
        };
        if *owner_is_there.entry(owner).or_insert_with(|| exists(owner)) {
            gone.push(folder);
        }
    }
    gone
}

/// The folders that are still gone, asked again under the lock of the file they are about to leave: a task may
/// have made its worktree again.
pub fn still_gone<'a>(gone: &[&'a str], mut exists: impl FnMut(&str) -> bool) -> Vec<&'a str> {
    gone.iter()
        .copied()
        .filter(|folder| !exists(folder))
        .collect()
}
