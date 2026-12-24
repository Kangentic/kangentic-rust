//! What the app hands an adapter, until the crate of `agent-adapter.ts` has it.
//!
//! These are types of that file, with the fields the adapters of this crate read.

use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget};
use kangentic_shared_types::{OrUnknown, PermissionMode, ResolvedExecutionTarget};
use serde::Deserialize;

/// `SpawnCommandOptions`: what the command line of a session is built from. An empty text is none, unless a field
/// says otherwise.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnCommandOptions {
    pub agent_path: String,
    pub prompt: Option<String>,
    pub cwd: String,
    pub permission_mode: OrUnknown<PermissionMode>,
    /// The agent's own id of the conversation.
    pub session_id: Option<String>,
    #[serde(default)]
    pub resume: bool,
    /// Where the hooks append the session's events.
    pub events_output_path: Option<String>,
    pub shell: Option<String>,
    #[serde(default)]
    pub mcp_server_enabled: bool,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// A resume says no permission mode, so the CLI goes on in the one the conversation was in.
    #[serde(default)]
    pub keep_session_permission_mode: bool,
    /// For a workflow's own agent: no tool that changes a file or runs a command.
    #[serde(default)]
    pub read_only: bool,
    /// The agent's own server, when the session runs there.
    pub execution_target: Option<ResolvedExecutionTarget>,
    /// Where the CLI runs when that is not this computer.
    #[serde(skip)]
    pub cli_target: Option<CliTarget>,
}

impl SpawnCommandOptions {
    /// A new session with nothing else said about it.
    #[must_use]
    pub fn new(
        agent_path: impl Into<String>,
        cwd: impl Into<String>,
        permission_mode: PermissionMode,
    ) -> Self {
        Self {
            agent_path: agent_path.into(),
            prompt: None,
            cwd: cwd.into(),
            permission_mode: permission_mode.into(),
            session_id: None,
            resume: false,
            events_output_path: None,
            shell: None,
            mcp_server_enabled: false,
            mcp_server_url: None,
            mcp_server_token: None,
            model: None,
            effort: None,
            keep_session_permission_mode: false,
            read_only: false,
            execution_target: None,
            cli_target: None,
        }
    }

    #[must_use]
    pub fn place(&self) -> Option<&CliPlace> {
        self.cli_target.as_ref().map(CliTarget::place)
    }

    /// The address and the token of the app's MCP server, when the session gets it.
    pub(crate) fn mcp_server(&self) -> Option<(&str, &str)> {
        let url = filled(self.mcp_server_url.as_deref())?;
        let token = filled(self.mcp_server_token.as_deref())?;
        self.mcp_server_enabled.then_some((url, token))
    }
}

/// The text, unless it is empty.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// `SettingsChangeSpec`: what a card's new column changes for its running session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChangeSpec {
    pub model: Option<String>,
    #[serde(default)]
    pub model_changed: bool,
    pub effort: Option<String>,
    #[serde(default)]
    pub effort_changed: bool,
}

impl SettingsChangeSpec {
    /// The new model, when it changed and is not cleared.
    pub(crate) fn new_model(&self) -> Option<&str> {
        filled(self.model.as_deref()).filter(|_| self.model_changed)
    }

    /// The new effort, when it changed and is not cleared.
    pub(crate) fn new_effort(&self) -> Option<&str> {
        filled(self.effort.as_deref()).filter(|_| self.effort_changed)
    }
}

/// The model a command names, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfiguredModel {
    pub id: String,
    pub display_name: String,
}
