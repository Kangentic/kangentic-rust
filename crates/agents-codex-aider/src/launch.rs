//! What a launch passes to an adapter: `SpawnCommandOptions` and its neighbors in `agent-adapter.ts`, as far as
//! Aider and Codex read them.

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_print::CliPrintError;
use kangentic_agent_common::agent::cli_target::CliTarget;
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_shared_types::{
    Activity, AgentCallUsage, PermissionMode, SessionEvent, SessionUsagePatch, TranscriptEntry,
};
use serde::{Deserialize, Serialize};

/// `SpawnCommandOptions`: what a session is started with.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnCommandOptions {
    pub agent_path: String,
    pub task_id: String,
    pub prompt: Option<String>,
    pub cwd: String,
    pub permission_mode: PermissionMode,
    pub project_root: Option<String>,
    /// The agent's own id of the conversation.
    pub session_id: Option<String>,
    #[serde(default)]
    pub resume: bool,
    #[serde(default)]
    pub non_interactive: bool,
    pub events_output_path: Option<String>,
    pub shell: Option<String>,
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<String>,
    pub browser_automation_enabled: Option<bool>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub launch_options: Option<IndexMap<String, bool>>,
    pub task_process_tag: Option<String>,
    /// The app's id of the session.
    pub pty_session_id: Option<String>,
    #[serde(default)]
    pub read_only: bool,
    pub system_prompt: Option<String>,
    pub edit_folders: Option<Vec<String>>,
    /// The CLI in a distro or on a host. `None` for one on this computer.
    #[serde(skip)]
    pub cli_target: Option<CliTarget>,
}

/// `SettingsChangeSpec`: what a column move changes in a running session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChangeSpec {
    pub model: Option<String>,
    pub model_changed: bool,
    pub effort: Option<String>,
    pub effort_changed: bool,
}

/// The model a command names, as `configuredModelFromCommand` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfiguredModel {
    pub id: String,
    pub display_name: String,
}

/// `ParsedTranscript`: a conversation, and the file it was read from.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
}

/// `SessionHistoryParseResult`: what a session's history file says about the running session.
///
/// The original names its `usage` a whole `SessionUsage` and leaves parts of it out. The missing parts matter,
/// because the caller merges what is there into what it knows. So it is a patch here.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct HistoryParse {
    pub usage: Option<SessionUsagePatch>,
    pub events: Vec<SessionEvent>,
    pub activity: Option<Activity>,
}

/// Why a run gave no title or answer.
#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliPrintError),
}

/// Takes what one run cost.
pub type OnUsage = Box<dyn FnOnce(AgentCallUsage) + Send>;

/// `AnswerFromContextOptions` and `SummarizeOptions`, as far as these two agents read them.
#[derive(Default)]
pub struct AnswerOptions {
    pub effort: Option<String>,
    /// Where the run may leave its files. The working folder when it is missing.
    pub run_directory: Option<String>,
    pub on_usage: Option<OnUsage>,
}

impl std::fmt::Debug for AnswerOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AnswerOptions")
            .field("effort", &self.effort)
            .field("run_directory", &self.run_directory)
            .finish_non_exhaustive()
    }
}
