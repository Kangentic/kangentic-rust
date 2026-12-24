//! What an adapter is given, where another adapter's crate does not have it yet.

use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget};
use kangentic_agent_launch::hooks::{SessionMcpServer, offers_mark_background_service};
use kangentic_shared_types::PermissionMode;

use crate::text::filled;
use crate::{AgentServices, McpConnection, ParsedTranscriptWindow};

/// The answer for a conversation that has no file.
pub(crate) const fn window_without_source(start_byte: u64) -> ParsedTranscriptWindow {
    ParsedTranscriptWindow {
        entries: Vec::new(),
        source_path: None,
        next_byte_offset: start_byte,
        total_bytes: 0,
        first_byte_offset: start_byte,
        end_byte: start_byte,
    }
}

/// What builds the command that starts an agent: the members of `SpawnCommandOptions` these adapters read.
#[derive(Clone)]
pub struct SpawnCommandOptions {
    pub agent_path: String,
    pub prompt: Option<String>,
    pub cwd: String,
    pub permission_mode: PermissionMode,
    pub session_id: Option<String>,
    pub resume: bool,
    pub non_interactive: bool,
    pub status_output_path: Option<String>,
    pub events_output_path: Option<String>,
    pub capture_prompt_text: bool,
    pub shell: Option<String>,
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub pty_session_id: Option<String>,
    pub cli_target: Option<CliTarget>,
    /// The project a worktree belongs to.
    pub project_root: Option<String>,
    /// Folders beside `cwd` the agent may read.
    pub readable_directories: Vec<String>,
    /// `account?.kind === 'folder'`: the session runs on an account with a login of its own.
    pub has_account_folder: bool,
}

impl SpawnCommandOptions {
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
            permission_mode,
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
            pty_session_id: None,
            cli_target: None,
            project_root: None,
            readable_directories: Vec::new(),
            has_account_folder: false,
        }
    }

    /// The place the CLI runs in, when that is not this computer.
    #[must_use]
    pub fn place(&self) -> Option<&CliPlace> {
        self.cli_target.as_ref().map(CliTarget::place)
    }

    /// Whether a launch writes files into the folder: the app's hooks, its server, or both.
    pub(crate) fn writes_folder_files(&self) -> bool {
        filled(self.events_output_path.as_deref()).is_some() || self.mcp_connection().is_some()
    }

    /// Whether a hint about background commands may name the tool that marks one.
    pub(crate) fn offers_mark_background_service(&self, services: &AgentServices) -> bool {
        let server = SessionMcpServer {
            enabled: self.mcp_server_enabled,
            url: self.mcp_server_url.as_deref(),
            token: self.mcp_server_token.as_deref(),
        };
        offers_mark_background_service(server, services.names_task_session)
    }

    /// The app's MCP server, unless it is off or an address or a token is missing.
    #[must_use]
    pub fn mcp_connection(&self) -> Option<McpConnection<'_>> {
        if self.mcp_server_enabled == Some(false) {
            return None;
        }
        Some(McpConnection {
            url: filled(self.mcp_server_url.as_deref())?,
            token: filled(self.mcp_server_token.as_deref())?,
        })
    }
}
