//! The browser profile a pane keeps its cookies and storage in: one per task, one for a project's Command
//! Terminals, and one with a project's own sign-ins.

use super::{is_command_terminal_browser_owner, parse_design_agent_browser_owner};

/// The profile of a pane with no project or no task.
pub const BROWSER_PARTITION: &str = "persist:kangentic-browser";
/// The folder that profile is kept in.
pub const LEGACY_BROWSER_PARTITION_DIR_NAME: &str = "kangentic-browser";

/// An id as it stands in a profile's name: lowercase, with no dashes.
#[must_use]
pub fn normalize_partition_id(id: &str) -> String {
    id.replace('-', "").to_lowercase()
}

fn known(id: Option<&str>) -> Option<&str> {
    id.filter(|id| !id.is_empty())
}

#[must_use]
pub fn browser_partition_for_task(project_id: Option<&str>, task_id: Option<&str>) -> String {
    match (known(project_id), known(task_id)) {
        (Some(project_id), Some(task_id)) => format!(
            "persist:kng-{}-{}",
            normalize_partition_id(project_id),
            normalize_partition_id(task_id)
        ),
        _ => BROWSER_PARTITION.to_owned(),
    }
}

/// One profile for all of a project's Command Terminals.
#[must_use]
pub fn browser_partition_for_command_terminals(project_id: Option<&str>) -> String {
    project_partition(project_id, "terminals")
}

/// The profile of whoever owns the pane. A Design agent shares its task's.
#[must_use]
pub fn browser_partition_for_owner(project_id: Option<&str>, owner_key: Option<&str>) -> String {
    if owner_key.is_some_and(is_command_terminal_browser_owner) {
        return browser_partition_for_command_terminals(project_id);
    }
    let designed_task_id = owner_key.and_then(parse_design_agent_browser_owner);
    browser_partition_for_task(project_id, designed_task_id.or(owner_key))
}

/// The profile that holds a project's own sign-ins, which new panes start from.
#[must_use]
pub fn browser_partition_for_project_identity(project_id: Option<&str>) -> String {
    project_partition(project_id, "identity")
}

fn project_partition(project_id: Option<&str>, name: &str) -> String {
    known(project_id).map_or_else(
        || BROWSER_PARTITION.to_owned(),
        |project_id| format!("persist:kng-{}-{name}", normalize_partition_id(project_id)),
    )
}

/// The folder a profile is kept in.
#[must_use]
pub fn partition_dir_name(partition: &str) -> &str {
    partition.strip_prefix("persist:").unwrap_or(partition)
}

/// What a profile's folder name says about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParsedPartitionDir<'a> {
    Task {
        project_id: &'a str,
        task_id: &'a str,
    },
    Identity {
        project_id: &'a str,
    },
    Terminals {
        project_id: &'a str,
    },
}

/// Reads a profile's folder name. The ids in it have no dashes.
#[must_use]
pub fn parse_kng_partition_dir(name: &str) -> Option<ParsedPartitionDir<'_>> {
    let (project_id, rest) = name.strip_prefix("kng-")?.split_once('-')?;
    if !is_lower_hex(project_id, 32) {
        return None;
    }
    match rest {
        "identity" => Some(ParsedPartitionDir::Identity { project_id }),
        "terminals" => Some(ParsedPartitionDir::Terminals { project_id }),
        task_id if is_lower_hex(task_id, 32) => Some(ParsedPartitionDir::Task {
            project_id,
            task_id,
        }),
        _ => None,
    }
}

#[must_use]
pub fn is_kng_partition_dir_name(name: &str) -> bool {
    parse_kng_partition_dir(name).is_some()
}

/// Whether the folder is a profile of the first browser version, which had one per worktree.
#[must_use]
pub fn is_legacy_worktree_jar_dir_name(name: &str) -> bool {
    name.strip_prefix("kngbrowser-")
        .is_some_and(|id| is_lower_hex(id, 8))
}

fn is_lower_hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
