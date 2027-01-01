//! What an agent's command is built from.

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, to_stored_cli_target};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_shared_types::{AgentAccountKind, ResolvedExecutionTarget, Secret};
use serde::{Serialize, Serializer};

use crate::StoredMode;

/// The login a session runs on (`ResolvedAccount`).
#[derive(Clone, PartialEq, Serialize)]
pub struct ResolvedAccount {
    pub id: String,
    pub agent: String,
    pub kind: AgentAccountKind,
    /// What the login adds to the agent's environment. It can hold keys.
    pub env: Environment,
}

/// `SpawnCommandOptions`, as far as a task's start fills it in. A `None` is a missing key, except in the last
/// two before `session_start_context`, which are `null` then.
///
/// Its JSON names the launch ([`launch_key_of`](crate::spawn::early_agent::launch_key_of)), so a member an adapter's
/// command depends on has to be in it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnCommandOptions {
    pub agent_path: String,
    pub task_id: String,
    /// The message on the command line. `None` for one that is typed later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub cwd: String,
    pub permission_mode: StoredMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    /// The agent's own conversation: the one to continue, or the id of the new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub resume: bool,
    pub non_interactive: bool,
    pub status_output_path: String,
    pub events_output_path: String,
    pub shell: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_server_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_automation_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_server_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_server_token: Option<Secret>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The agent server the session runs on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_target: Option<ResolvedExecutionTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_options: Option<IndexMap<String, bool>>,
    /// Marks the processes of the task.
    pub task_process_tag: String,
    pub pty_session_id: String,
    /// The agent may be told to skip all permission checks once its plan is approved.
    pub bypass_available: bool,
    /// Says nothing about the mode, because the CLI restores the one the user last set.
    pub keep_session_permission_mode: bool,
    /// Where the CLI runs, when that is not this computer.
    #[serde(serialize_with = "stored_place")]
    pub cli_target: Option<CliTarget>,
    pub account: Option<ResolvedAccount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_start_context: Option<String>,
}

impl SpawnCommandOptions {
    #[must_use]
    pub fn place(&self) -> Option<&CliPlace> {
        self.cli_target.as_ref().map(CliTarget::place)
    }
}

/// The original writes the whole of the place, with functions left out. Two launches are only ever compared in
/// one run of the app, so the form of a session's row says enough.
fn stored_place<S: Serializer>(
    target: &Option<CliTarget>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let stored = target
        .as_ref()
        .map(|target| to_stored_cli_target(target.place()));
    stored.serialize(serializer)
}
