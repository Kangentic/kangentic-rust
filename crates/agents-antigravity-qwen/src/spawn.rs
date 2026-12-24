//! What the app hands an adapter, until the crate of `agent-adapter.ts` has it.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::answer_session::OnAnswerEvent;
use kangentic_agent_common::agent::cli_print::{CliPrintError, CliRuns};
use kangentic_agent_common::agent::cli_target::{CliTarget, CliTargets, ReadEnvironment};
use kangentic_agent_common::agent::hook_utils::AgentHook;
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_common::utility_process::off_main_pty::OffMainPtySpawner;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{AgentCallUsage, OrUnknown, PermissionMode, TranscriptEntry};
use serde::{Deserialize, Serialize};

use crate::antigravity::print::PrintError;

/// The parts of `SpawnCommandOptions` these two adapters read.
#[derive(Clone)]
pub struct SpawnOptions<'a> {
    pub agent_path: &'a str,
    pub cwd: &'a str,
    pub permission_mode: OrUnknown<PermissionMode>,
    pub prompt: Option<&'a str>,
    /// The agent's own id of the conversation.
    pub session_id: Option<&'a str>,
    pub resume: bool,
    /// The run ends after its prompt.
    pub non_interactive: bool,
    pub shell: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub status_output_path: Option<&'a str>,
    pub events_output_path: Option<&'a str>,
    /// The app's id of the terminal.
    pub pty_session_id: Option<&'a str>,
    /// Where the CLI runs, when that is not this computer.
    pub cli_target: Option<&'a CliTarget>,
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<&'a str>,
    pub mcp_server_token: Option<&'a str>,
}

impl<'a> SpawnOptions<'a> {
    #[must_use]
    pub fn new(agent_path: &'a str, cwd: &'a str) -> Self {
        Self {
            agent_path,
            cwd,
            permission_mode: PermissionMode::Default.into(),
            prompt: None,
            session_id: None,
            resume: false,
            non_interactive: false,
            shell: None,
            model: None,
            effort: None,
            status_output_path: None,
            events_output_path: None,
            pty_session_id: None,
            cli_target: None,
            mcp_server_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
        }
    }

    /// The address and the token of the app's MCP server, for a launch that gets it.
    pub(crate) fn mcp_server(&self) -> Option<(&'a str, &'a str)> {
        if self.mcp_server_enabled == Some(false) {
            return None;
        }
        full(self.mcp_server_url).zip(full(self.mcp_server_token))
    }
}

/// JavaScript takes an empty text for a missing one.
pub(crate) fn full(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// When a file was made, in milliseconds: `stats.birthtimeMs`. `None` where the disk does not say.
pub type ReadBirthTime = Arc<dyn Fn(&str) -> Option<f64> + Send + Sync>;

/// [`ReadBirthTime`] from this computer's disk.
#[must_use]
pub fn system_birth_time() -> ReadBirthTime {
    Arc::new(|path| {
        let created = std::fs::metadata(path).ok()?.created().ok()?;
        Some(created.duration_since(UNIX_EPOCH).ok()?.as_secs_f64() * 1000.0)
    })
}

/// What both adapters are made from. The app has one of each.
#[derive(Clone)]
pub struct AdapterServices {
    pub disk: Arc<dyn Disk>,
    pub detection: Arc<DetectionServices>,
    pub targets: Arc<CliTargets>,
    pub runs: Arc<CliRuns>,
    pub hook: AgentHook,
    /// Opens a terminal in this process, for when the pty host cannot.
    pub open_pty: OffMainPtySpawner,
    pub birth_time: ReadBirthTime,
    pub platform: Platform,
    pub environment: ReadEnvironment,
    /// The user's home folder.
    pub home: String,
    /// `os.tmpdir()`
    pub temp_directory: String,
}

/// Why a headless run of an agent gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum AgentRunError {
    /// The WSL distribution the CLI is in could not be read.
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliPrintError),
    #[error(transparent)]
    Print(#[from] PrintError),
    #[error("summarize produced empty output")]
    EmptyTitle,
}

/// Takes what one run cost.
pub type OnUsage = Box<dyn FnOnce(AgentCallUsage) + Send>;

/// `AnswerFromContextOptions` and `SummarizeOptions`, as far as these two agents read them.
#[derive(Default)]
pub struct AnswerOptions<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub on_event: Option<OnAnswerEvent>,
    pub on_usage: Option<OnUsage>,
}

/// `ParsedTranscript`: a conversation, and the file it was read from.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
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
