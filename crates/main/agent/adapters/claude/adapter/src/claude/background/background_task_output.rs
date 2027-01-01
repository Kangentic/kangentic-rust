//! `background-task-output.ts`: the file Claude writes the output of a background command to.
//!
//! It is `<temp>/claude/<folder>/<conversation>/tasks/<id>.output`. While it grows, the command runs.

use kangentic_agent_common::agent::cli::cli_target::{
    cli_path_for_target, host_path_for_target, place_from_stored,
};
use kangentic_agent_common::files::EntryKind;
use kangentic_shared_types::StoredCliTarget;

use crate::Machine;

use super::background_shell_transcript::is_short_id;

/// The name Claude gives the folder of a working folder here. It is not
/// [`claude_project_slug`](crate::claude::transcript::transcript_parser::claude_project_slug), which replaces more.
#[must_use]
pub fn claude_tasks_cwd_slug(cwd: &str) -> String {
    cwd.replace(['\\', '/', ':', '.'], "-")
}

/// The output of the command with this id, or `None` when there is none. A resumed conversation has another id than
/// the app knows, so every conversation of the folder is asked, and the newest file is it.
///
/// For a Claude in a WSL distro it is in the distro's own `/tmp`.
#[must_use]
pub fn resolve_background_task_output_file(
    machine: &Machine,
    cwd: &str,
    shell_id: &str,
    cli_target: Option<&StoredCliTarget>,
) -> Option<String> {
    if !is_short_id(shell_id) {
        return None;
    }
    let place = cli_target.and_then(place_from_stored);
    let (temporary_root, cwd) = match &place {
        Some(place) => (
            host_path_for_target("/tmp", Some(place), machine.platform),
            cli_path_for_target(cwd, Some(place), machine.platform),
        ),
        None => (machine.temp_directory.clone(), cwd.to_owned()),
    };
    let folder = machine.join(&[&temporary_root, "claude", &claude_tasks_cwd_slug(&cwd)]);
    let file_name = format!("{shell_id}.output");
    let mut newest: Option<(i128, String)> = None;
    for conversation in machine.names_in(&folder).ok()? {
        let candidate = machine.join(&[&folder, &conversation, "tasks", &file_name]);
        let Ok(stat) = machine.disk.stat(&candidate) else {
            continue;
        };
        let is_newer = newest
            .as_ref()
            .is_none_or(|(modified_ns, _)| stat.modified_ns > *modified_ns);
        if stat.kind == EntryKind::File && is_newer {
            newest = Some((stat.modified_ns, candidate));
        }
    }
    newest.map(|(_, path)| path)
}
