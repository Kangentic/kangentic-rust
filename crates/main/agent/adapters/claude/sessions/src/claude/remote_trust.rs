//! `remote-trust.ts`: what a start of Claude on an SSH host needs from the files there. It is what
//! [`super::trust_manager`] does here, but the host's own program changes the file, under Claude's lock.
//!
//! The host's settings are copied into the folders the command builder reads on this computer.

use std::io;

use futures_util::future::{try_join, try_join_all};
use kangentic_agent_claude::Machine;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, SshCliPlace, cli_path_for_target};
use kangentic_agent_common::agent::host_files::{JsonPatchOp, JsonPatchRequest, PlaceFiles};
use kangentic_agent_common::files::is_not_found;
use kangentic_agent_common::process::NodeError;
use serde_json::{Value, json};

use crate::{blocking, going_on};

const LOG_TAG: &str = "[CLAUDE_REMOTE_TRUST]";

#[derive(Debug, thiserror::Error)]
pub enum RemoteTrustError {
    #[error("This host has no connection to edit its Claude files through.")]
    NoConnection,
    #[error("The host's Claude settings could not be edited: bad-patch.")]
    BadPatch,
    /// The host was asked and did not answer.
    #[error(transparent)]
    Host(#[from] NodeError),
    /// A copy could not be kept on this computer.
    #[error(transparent)]
    Disk(#[from] io::Error),
}

/// `remoteClaudeSpawnPatch(directoryOnHost, hostHome)`: the change that trusts a folder on the host and enables the
/// app's MCP server for it. The project of a worktree is trusted as well, unless it holds the host's home.
#[must_use]
pub fn remote_claude_spawn_patch(directory_on_host: &str, host_home: &str) -> Vec<JsonPatchOp> {
    let project = directory_on_host.split_once("/.kangentic/worktrees/");
    let project = project.map(|(project, _)| project);
    let at = |folder: &str, key: &str| ["projects", folder, key].map(str::to_owned).to_vec();
    let set_default = |folder: &str, key: &str| JsonPatchOp::SetDefault {
        at: at(folder, key),
        value: json!([]),
    };
    let trusted = |folder: &str| JsonPatchOp::Set {
        at: at(folder, "hasTrustDialogAccepted"),
        value: Value::Bool(true),
    };
    let mut ops = vec![
        JsonPatchOp::CopyIfAbsent {
            from: at(
                project.unwrap_or(directory_on_host),
                "enabledMcpjsonServers",
            ),
            at: at(directory_on_host, "enabledMcpjsonServers"),
            fallback: json!([]),
        },
        set_default(directory_on_host, "allowedTools"),
        set_default(directory_on_host, "disabledMcpjsonServers"),
        trusted(directory_on_host),
        JsonPatchOp::AddToArray {
            at: at(directory_on_host, "enabledMcpjsonServers"),
            value: json!("kangentic"),
        },
        JsonPatchOp::Set {
            at: vec!["diffSidebarOpen".to_owned()],
            value: Value::Bool(false),
        },
    ];
    let home = host_home.trim_end_matches('/');
    let holds_home = |project: &str| {
        let below = home.strip_prefix(project);
        below.is_some_and(|below| below.is_empty() || below.starts_with('/'))
    };
    if let Some(project) = project.filter(|project| !holds_home(project)) {
        // After the copy above, which reads what the user approved there. This entry is the user's own, so the app's
        // server is not added.
        ops.extend([
            set_default(project, "allowedTools"),
            set_default(project, "enabledMcpjsonServers"),
            set_default(project, "disabledMcpjsonServers"),
            trusted(project),
        ]);
    }
    ops
}

/// `ensureRemoteClaudeSpawnConfig(workingDirectory, place)`: trusts the folder on the host and brings its settings here,
/// all at the same time.
///
/// # Errors
/// When the host cannot be asked, or a copy cannot be written. A lock that stays held and a file that is not JSON only
/// leave the change out.
pub async fn ensure_remote_claude_spawn_config(
    machine: &Machine,
    working_directory: &str,
    place: &SshCliPlace,
) -> Result<(), RemoteTrustError> {
    let files = place.files.as_ref().ok_or(RemoteTrustError::NoConnection)?;
    let platform = machine.platform;
    let cli_place = CliPlace::Ssh(place.clone());
    let on_host = |path: &str| cli_path_for_target(path, Some(&cli_place), platform);
    let directory = platform.resolve(&[working_directory]);
    let patch = JsonPatchRequest {
        path: format!("{}/.claude.json", place.home),
        ops: remote_claude_spawn_patch(&on_host(&directory), &place.home),
        lock_directory: Some(format!("{}/.claude.json.lock", place.home)),
    };

    let copy_of = |host_folder: &str, local_folder: &str, name: &str| {
        let host_path = format!("{host_folder}/.claude/{name}");
        (host_path, platform.join(&[local_folder, ".claude", name]))
    };
    let mut pulls = vec![copy_of(&place.home, &place.local_home, "settings.json")];
    for root in &place.roots {
        pulls.push(copy_of(&root.host, &root.local, "settings.json"));
        pulls.push(copy_of(&root.host, &root.local, "settings.local.json"));
    }
    // A worktree has its own of both. Claude reads the first there, and "always allow" is kept in the second.
    for name in ["settings.json", "settings.local.json"] {
        let own = platform.join(&[&directory, ".claude", name]);
        if !pulls.iter().any(|(_, local_path)| *local_path == own) {
            pulls.push((on_host(&own), own));
        }
    }
    // The first failure is the answer, and the others go on. A patch that fails does not keep the settings from coming
    // here.
    let host = files.clone();
    let patched = going_on(async move {
        host.0
            .json_patch(patch)
            .await
            .map_err(RemoteTrustError::from)
    });
    let pulls = pulls.into_iter().map(|(host_path, local_path)| {
        going_on(pull_file(
            machine.clone(),
            files.clone(),
            host_path,
            local_path,
        ))
    });
    let pulls: Vec<_> = pulls.collect();
    let (result, _) = try_join(patched, try_join_all(pulls)).await?;
    if result.applied {
        return Ok(());
    }
    let reason = result.reason.as_deref().unwrap_or("undefined");
    if reason == "bad-patch" {
        return Err(RemoteTrustError::BadPatch);
    }
    // The session then asks once. A write could lose what the user has there.
    tracing::warn!(
        "{LOG_TAG} Skipping the trust edit on host {}: {reason}",
        place.host_id
    );
    Ok(())
}

/// Copies a file of the host here, or removes the copy when the host has none.
async fn pull_file(
    machine: Machine,
    files: PlaceFiles,
    host_path: String,
    local_path: String,
) -> Result<(), RemoteTrustError> {
    let answer = files.0.read_file(&host_path).await?;
    let content = answer.content.filter(|_| answer.exists);
    let keep = move || {
        let disk = &machine.disk;
        let Some(content) = content else {
            let removed = disk.remove_file(&local_path);
            return removed.or_else(|error| {
                if is_not_found(&error) {
                    Ok(())
                } else {
                    Err(error)
                }
            });
        };
        // A copy that did not change keeps its time, which a watcher looks at.
        if disk
            .read_text(&local_path)
            .is_ok_and(|existing| existing == content)
        {
            return Ok(());
        }
        disk.create_directories(&machine.platform.dirname(&local_path))?;
        disk.write(&local_path, content.as_bytes())
    };
    Ok(blocking(keep).await?)
}
