//! What the app hands an adapter, until the crate of `agent-adapter.ts` has it.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli_print::{CliPrintError, CliRuns};
use kangentic_agent_common::agent::cli_target::{CliTarget, CliTargets, ReadEnvironment};
use kangentic_agent_common::agent::hook_utils::AgentHook;
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{Number, OrUnknown, PermissionMode, TranscriptEntry};

use crate::store::StoreAccess;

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
            events_output_path: None,
            pty_session_id: None,
            cli_target: None,
            mcp_server_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
        }
    }

    /// `options.sessionId || null`
    pub(crate) fn session_id(&self) -> Option<&'a str> {
        full(self.session_id)
    }

    /// `options.prompt || null`
    pub(crate) fn prompt(&self) -> Option<&'a str> {
        full(self.prompt)
    }

    /// `options.eventsOutputPath || null`
    pub(crate) fn events_output_path(&self) -> Option<&'a str> {
        full(self.events_output_path)
    }
}

/// JavaScript takes an empty text for a missing one.
pub(crate) fn full(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// What both adapters are made from. The app has one of each.
#[derive(Clone)]
pub struct AdapterServices {
    pub disk: Arc<dyn Disk>,
    pub store: StoreAccess,
    pub detection: Arc<DetectionServices>,
    pub targets: Arc<CliTargets>,
    pub runs: Arc<CliRuns>,
    pub hook: AgentHook,
    pub platform: Platform,
    pub environment: ReadEnvironment,
    /// The user's home folder.
    pub home: String,
}

/// Why a headless run of an agent gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum AgentRunError {
    /// The WSL distribution the CLI is in could not be read.
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliPrintError),
}

/// `ParsedTranscript` of `agent-adapter.ts`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
    pub total_position: Option<Number>,
}
