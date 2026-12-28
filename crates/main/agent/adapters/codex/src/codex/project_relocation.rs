//! `project-relocation.ts`: Codex's trust in a project, moved along when the project moves.
//!
//! Codex resumes a conversation by its id alone, so its rollouts stay as they are.

use std::collections::HashSet;

use kangentic_agent_common::shared::paths::replace_path_prefix;
use kangentic_agent_launch::folders::{RewriteOptions, atomic_write_file_with_backup};

use super::config_toml::{
    CodexConfig, ConfigPaths, ParsedHeader, apply_long_path_prefix, config_toml_path,
    normalize_for_compare, parse_header_line, strip_long_path_prefix,
};
use crate::Machine;

impl CodexConfig {
    /// `migrateCodexProjectData(oldProjectPath, newProjectPath)`: gives each table of the project, and of a folder
    /// in it, the new path. Goes on when nobody waits for it. Has to be called inside a tokio runtime.
    pub async fn migrate_project_data(&self, old_project_path: &str, new_project_path: &str) {
        let (old, new) = (old_project_path.to_owned(), new_project_path.to_owned());
        self.change(move |machine| migrate(machine, &old, &new))
            .await;
    }
}

fn migrate(machine: &Machine, old_project_path: &str, new_project_path: &str) {
    let platform = machine.platform;
    let old = platform.resolve(&[old_project_path]);
    let new = platform.resolve(&[new_project_path]);
    let path = config_toml_path(machine, None);
    let Ok(content) = machine.disk.read_text(&path) else {
        return;
    };
    let compared = |folder: &str| normalize_for_compare(folder, ConfigPaths::Local(platform));
    let tables: HashSet<String> = content
        .split('\n')
        .filter_map(parse_header_line)
        .map(|header| compared(&header.inner_path))
        .collect();
    let moved = |line: &str| {
        let header = parse_header_line(line)?;
        let folder = strip_long_path_prefix(&header.inner_path);
        let moved =
            replace_path_prefix(folder, &old, &new, platform).filter(|moved| !moved.is_empty())?;
        // Codex cannot read a file with two tables of one name.
        if tables.contains(&compared(&apply_long_path_prefix(
            &moved,
            header.had_long_path_prefix,
        ))) {
            return None;
        }
        let name = quoted_as_before(&moved, &header)?;
        Some(format!("{}{name}{}", header.prefix, header.suffix))
    };
    let mut has_changed = false;
    let lines = content.split('\n').map(|line| match moved(line) {
        Some(line) => {
            has_changed = true;
            line
        }
        None => line.to_owned(),
    });
    let lines: Vec<String> = lines.collect();
    if has_changed {
        let options = RewriteOptions {
            log_tag: "[CODEX_RELOCATE]",
            ..RewriteOptions::default()
        };
        atomic_write_file_with_backup(&*machine.disk, &path, &lines.join("\n"), options);
    }
}

/// `emitHeaderValue(rewrittenNative, parsed)`: the path with the quotes, the slashes and the long path mark the old
/// one had. `None` when those quotes cannot hold it.
fn quoted_as_before(moved: &str, header: &ParsedHeader) -> Option<String> {
    let old = strip_long_path_prefix(&header.inner_path);
    let has_only_forward_slashes =
        !header.had_long_path_prefix && old.contains('/') && !old.contains('\\');
    let moved = if has_only_forward_slashes {
        moved.replace('\\', "/")
    } else {
        moved.to_owned()
    };
    let value = apply_long_path_prefix(&moved, header.had_long_path_prefix);
    if header.quote == '\'' {
        return (!value.contains('\'')).then(|| format!("'{value}'"));
    }
    let escaped = value.replace('\\', r"\\").replace('"', "\\\"");
    Some(format!("\"{escaped}\""))
}
