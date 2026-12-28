//! A project that moved: the folders Copilot notes for each of its sessions.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::replace_path_prefix;
use kangentic_agent_launch::folders::{RewriteOptions, atomic_write_file_with_backup};

use super::home::copilot_home_directory;
use super::session_state::{kangentic_config_homes, project_sessions_dir, session_state_root};
use crate::Machine;
use crate::folders::folder_names;

/// `migrateCopilotProjectData(oldProjectPath, newProjectPath)`. A file that cannot be read or written stays as it is.
pub fn migrate_copilot_project_data(
    machine: &Machine,
    old_project_path: &str,
    new_project_path: &str,
) {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let [old, new] = [old_project_path, new_project_path].map(|path| platform.resolve(&[path]));
    let of_launches = kangentic_config_homes(disk, platform, &project_sessions_dir(&new, platform));
    let homes = std::iter::once(copilot_home_directory(machine, None)).chain(of_launches);
    for state_root in homes.map(|home| session_state_root(&home, platform)) {
        for session in folder_names(disk, platform, &state_root) {
            let path = platform.join(&[&state_root, &session, "workspace.yaml"]);
            let Ok(content) = disk.read_text(&path) else {
                continue;
            };
            if let Some(rewritten) = with_moved_paths(&content, |path| {
                replace_path_prefix(path, &old, &new, platform).filter(|moved| !moved.is_empty())
            }) {
                let options = RewriteOptions {
                    backup: false,
                    log_tag: "[COPILOT_RELOCATE]",
                };
                atomic_write_file_with_backup(disk, &path, &rewritten, options);
            }
        }
    }
}

/// The text with each path that `moved` answers for in its new place. `None` when there is none.
fn with_moved_paths(content: &str, moved: impl Fn(&str) -> Option<String>) -> Option<String> {
    static PATH_LINE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(\s*)(cwd|git_root):(\s*)(.*?)(\s*\r?)$", ""));
    let mut has_changed = false;
    let lines = content.split('\n').map(|line| {
        let rewrite = || {
            let found = PATH_LINE.captures(line)?;
            let part = |group: usize| found.get(group).map_or("", |part| part.as_str());
            let (value, quote) = without_quotes(part(4));
            if value.is_empty() {
                return None;
            }
            let path = moved(value).filter(|path| path != value)?;
            let (indent, key, gap, trailing) = (part(1), part(2), part(3), part(5));
            Some(format!("{indent}{key}:{gap}{quote}{path}{quote}{trailing}"))
        };
        let rewritten = rewrite();
        has_changed |= rewritten.is_some();
        rewritten.unwrap_or_else(|| line.to_owned())
    });
    let lines: Vec<String> = lines.collect();
    has_changed.then(|| lines.join("\n"))
}

fn without_quotes(raw: &str) -> (&str, &str) {
    for quote in ["\"", "'"] {
        let inside = raw
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote));
        if let Some(value) = inside {
            return (value, quote);
        }
    }
    (raw, "")
}
