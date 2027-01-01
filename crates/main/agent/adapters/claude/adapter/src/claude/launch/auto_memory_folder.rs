//! `auto-memory-folder.ts`: where Claude keeps what it remembers of a project, for a session on an account.
//!
//! In an account's folder that path leads through a link, and Claude asks the user before each write through one. So
//! the session is given the same folder by its real path.

use kangentic_agent_launch::git_exclude::{resolve_git_common_dir, resolve_git_dir};
use serde_json::{Map, Value};

use crate::Machine;
use crate::json;

use crate::claude::transcript::transcript_parser::claude_project_slug;

const SETTING: &str = "autoMemoryDirectory";

/// The folder Claude names a session's memory after: the main checkout of its repository, and outside one the folder
/// of the session.
///
/// `None` when it cannot be told, as for a worktree of a repository whose git folder sits apart.
#[must_use]
pub fn claude_memory_project_folder(machine: &Machine, cwd: &str) -> Option<String> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let start = platform.resolve(&[cwd]);
    let mut directory = start.clone();
    while !disk.exists(&machine.join(&[&directory, ".git"])) {
        let parent = platform.dirname(&directory);
        if parent == directory {
            return Some(start);
        }
        directory = parent;
    }
    let common_directory = resolve_git_common_dir(disk, platform, &directory)?;
    if platform.basename(&common_directory) == ".git" {
        return Some(platform.dirname(&common_directory));
    }
    let git_directory = resolve_git_dir(disk, platform, &directory);
    let is_linked_worktree =
        git_directory.is_some_and(|git| disk.exists(&machine.join(&[&git, "commondir"])));
    (!is_linked_worktree).then_some(directory)
}

fn names_own_memory_folder(machine: &Machine, settings_path: &str) -> bool {
    let text = machine.disk.read_text(settings_path).ok();
    text.and_then(|text| json::parse_record(&text))
        .is_some_and(|settings| settings.contains_key(SETTING))
}

/// The `autoMemoryDirectory` for the settings of a session, or `None` to set none: it runs on the agent's own home, the
/// user or the project named a folder, or the folder cannot be told.
///
/// `account_folder` is the account's, and `base_settings` are the ones of the project that the session starts from.
#[must_use]
pub fn account_auto_memory_directory(
    machine: &Machine,
    account_folder: Option<&str>,
    default_home: &str,
    cwd: &str,
    base_settings: &Map<String, Value>,
) -> Option<String> {
    let account_folder = account_folder.filter(|folder| !folder.is_empty())?;
    if base_settings.contains_key(SETTING)
        || names_own_memory_folder(machine, &machine.join(&[account_folder, "settings.json"]))
    {
        return None;
    }
    let slug = claude_project_slug(&claude_memory_project_folder(machine, cwd)?);
    Some(machine.join(&[default_home, "projects", &slug, "memory"]))
}
