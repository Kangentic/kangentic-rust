//! `background-task-output.ts`: the file Claude writes the output of a background command to.
//!
//! It is `<temp>/claude/<folder>/<conversation>/tasks/<id>.output`. While it grows, the command runs.
//!
//! `<folder>` was made of the working folder until Claude changed it to 16 hex characters, and nobody knows of
//! what. From 2.1.334 on Claude reports the whole path with the command it starts, and that one is used. A version in
//! between has neither, so the app does not see its output. Never look through `<temp>/claude` for one: it holds
//! thousands of folders, and a file that is not found is asked for again at each look.

use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, host_path_for_target, place_from_stored,
};
use kangentic_agent_common::files::EntryKind;
use kangentic_shared_types::StoredCliTarget;

use crate::Machine;

use super::background_shell_transcript::is_short_id;

/// The name an older Claude gives the folder of a working folder here. It is not
/// [`claude_project_slug`](crate::claude::transcript::transcript_parser::claude_project_slug), which replaces more.
#[must_use]
pub fn claude_tasks_cwd_slug(cwd: &str) -> String {
    cwd.replace(['\\', '/', ':', '.'], "-")
}

/// The path Claude reported as this computer can open it, or `None` when it is not the file of this command. The
/// file itself is not looked at, because the caller does that.
fn reported_output_file(
    machine: &Machine,
    reported: &str,
    shell_id: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    let is_absolute = match place {
        Some(_) => reported.starts_with('/'),
        None => machine.platform.is_absolute(reported),
    };
    let mut parts = reported.rsplit(['/', '\\']);
    let names_the_file = parts.next() == Some(&format!("{shell_id}.output"));
    let is_it = is_absolute && names_the_file && parts.next() == Some("tasks");
    is_it.then(|| host_path_for_target(reported, place, machine.platform))
}

/// The output of the command with this id, or `None` when there is none. The path Claude reported wins. Without one
/// the file is looked for the way an older Claude named it. A resumed conversation has another id than the app knows,
/// so every conversation of the folder is asked, and the newest file is it.
///
/// For a Claude in a WSL distro it is in the distro's own `/tmp`. One on an SSH host has no file here, and a path of
/// its computer would name some other file of this one.
#[must_use]
pub fn resolve_background_task_output_file(
    machine: &Machine,
    cwd: &str,
    shell_id: &str,
    cli_target: Option<&StoredCliTarget>,
    reported_path: Option<&str>,
) -> Option<String> {
    if !is_short_id(shell_id) {
        return None;
    }
    let place = cli_target.and_then(place_from_stored);
    // A distro whose place was not kept is not this computer either.
    let is_unknown = cli_target.is_some() && place.is_none();
    if is_unknown || matches!(place, Some(CliPlace::Ssh(_))) {
        return None;
    }
    let reported = reported_path
        .and_then(|path| reported_output_file(machine, path, shell_id, place.as_ref()));
    if reported.is_some() {
        return reported;
    }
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
