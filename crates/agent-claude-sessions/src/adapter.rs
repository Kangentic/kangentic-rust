//! What the app hands an adapter, until the crate of `agent-adapter.ts` has it.
//!
//! These are types of that file, with the fields the adapters of this crate read.

use std::time::Duration;

pub use kangentic_agent_claude::claude::model_display_name::ConfiguredModel;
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
    /// The main checkout, when `cwd` is a worktree of it.
    pub project_root: Option<String>,
    pub permission_mode: OrUnknown<PermissionMode>,
    /// The agent's own id of the conversation.
    pub session_id: Option<String>,
    #[serde(default)]
    pub resume: bool,
    /// The CLI answers once and ends.
    #[serde(default)]
    pub non_interactive: bool,
    /// Where the agent's status goes. The session's other files are in the same folder.
    pub status_output_path: Option<String>,
    /// Where the hooks append the session's events.
    pub events_output_path: Option<String>,
    /// Reports the text of each prompt, for a Command Terminal to name itself by.
    #[serde(default)]
    pub capture_prompt_text: bool,
    pub shell: Option<String>,
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// A resume says no permission mode, so the CLI goes on in the one the conversation was in.
    #[serde(default)]
    pub keep_session_permission_mode: bool,
    /// The session may be switched to the mode that asks for nothing.
    #[serde(default)]
    pub bypass_available: bool,
    /// Answers Claude's warning about that mode.
    #[serde(default)]
    pub skip_bypass_warning: bool,
    #[serde(default)]
    pub browser_automation_enabled: bool,
    pub system_prompt: Option<String>,
    /// More folders the agent may read.
    #[serde(default)]
    pub readable_directories: Vec<String>,
    /// The only folders the agent's tools may write in. Set for a Design agent.
    pub edit_folders: Option<Vec<String>>,
    /// The folder of the account it runs on, when that is one.
    pub account_folder: Option<String>,
    /// What the agent is told when its session starts.
    pub session_start_context: Option<String>,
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
            project_root: None,
            permission_mode: permission_mode.into(),
            session_id: None,
            resume: false,
            non_interactive: false,
            status_output_path: None,
            events_output_path: None,
            capture_prompt_text: false,
            shell: None,
            mcp_server_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
            model: None,
            effort: None,
            keep_session_permission_mode: false,
            bypass_available: false,
            skip_bypass_warning: false,
            browser_automation_enabled: false,
            system_prompt: None,
            readable_directories: Vec::new(),
            edit_folders: None,
            account_folder: None,
            session_start_context: None,
            read_only: false,
            execution_target: None,
            cli_target: None,
        }
    }

    #[must_use]
    pub fn place(&self) -> Option<&CliPlace> {
        self.cli_target.as_ref().map(CliTarget::place)
    }

    /// `projectRoot || cwd`
    pub(crate) fn project_root_or_cwd(&self) -> &str {
        filled(self.project_root.as_deref()).unwrap_or(&self.cwd)
    }

    /// The address and the token of the app's MCP server, when the session gets it. Kilo has to be told so.
    pub(crate) fn mcp_server(&self) -> Option<(&str, &str)> {
        self.mcp_server_unless_off()
            .filter(|_| self.mcp_server_enabled == Some(true))
    }

    /// The same for Claude, which gets it unless it is told not to.
    pub(crate) fn mcp_server_unless_off(&self) -> Option<(&str, &str)> {
        let url = filled(self.mcp_server_url.as_deref())?;
        let token = filled(self.mcp_server_token.as_deref())?;
        (self.mcp_server_enabled != Some(false)).then_some((url, token))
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

/// One step of ending an agent by its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStep {
    Keys(&'static str),
    Wait(Duration),
}
