//! What an adapter is given, and what it answers with. The original keeps these in `agent-adapter.ts`.

use std::collections::HashSet;
use std::io;
use std::sync::Arc;

use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::{CliPrintError, CliRuns};
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::answer_run_directory::{
    AnswerDirectories, AnswerDirectoryError,
};
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::hooks::{SessionMcpServer, offers_mark_background_service};
use kangentic_shared_types::{
    Activity, Number, PermissionMode, SessionEvent, SessionUsagePatch, StoredCliTarget,
    TranscriptEntry, TranscriptTurnUsage,
};
use serde::Serialize;

use super::Machine;
use super::text::filled;

/// Numbers that other parts of the app own.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// How many UTF-16 units of a command an event keeps (`HOOK_DETAIL_CAP`).
    pub hook_detail_cap: usize,
    /// `SESSION_ID_CAPTURE_CEILING_MS`
    pub session_id_capture_ceiling_ms: i64,
    /// `parseWindowBytes()`, which is `MAX_PARSE_SOURCE_BYTES` in the app.
    pub parse_window_bytes: u64,
}

/// What answers the bridge of a run's MCP server, until it is dropped.
pub type RunRelay = Box<dyn Send>;

/// Starts a [`RunRelay`] for a run's folder and its events file: `new WslHookInbox(...).start()`.
pub type StartRunRelay = Arc<dyn Fn(&str, &str) -> RunRelay + Send + Sync>;

/// What an adapter works with. All three adapters share one of it.
#[derive(Clone)]
pub struct AgentServices {
    pub machine: Machine,
    pub detection: Arc<DetectionServices>,
    pub runs: Arc<CliRuns>,
    /// The folders of runs that answer a question.
    pub answers: Arc<AnswerDirectories>,
    pub start_run_relay: StartRunRelay,
    pub hook: AgentHook,
    pub limits: Limits,
    /// `urlNamesTaskSessionCaller`: whether the address of the app's MCP server names a task's agent or a Command
    /// Terminal as the caller.
    pub names_task_session: fn(&str) -> bool,
}

impl AgentServices {
    /// Whether a hint about background commands may name the tool that marks one.
    pub fn offers_mark_background_service(&self, options: &SpawnCommandOptions) -> bool {
        let server = SessionMcpServer {
            enabled: options.mcp_server_enabled,
            url: options.mcp_server_url.as_deref(),
            token: options.mcp_server_token.as_deref(),
        };
        offers_mark_background_service(server, self.names_task_session)
    }
}

/// How an adapter learns whether its agent works or waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityDetection {
    /// `ActivityDetection.hooks()`
    Hooks,
    /// `ActivityDetection.hooksAndPty(detectIdle)`: from the screen as well, through the adapter's
    /// `detect_idle` where it has one.
    HooksAndPty,
    /// `ActivityDetection.pty(detectIdle)`
    Pty,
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
        }
    }

    /// The place the CLI runs in, when that is not this computer.
    #[must_use]
    pub fn place(&self) -> Option<&CliPlace> {
        self.cli_target.as_ref().map(CliTarget::place)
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

/// Where the app's MCP server answers, and what it asks for.
#[derive(Clone, Copy)]
pub struct McpConnection<'options> {
    pub url: &'options str,
    pub token: &'options str,
}

/// Which session to look for on the disk: the options of `captureSessionIdFromFilesystem`.
#[derive(Clone)]
pub struct SessionIdSearch {
    /// `spawnedAt`, in milliseconds.
    pub spawned_at_ms: i64,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    /// How often to look. `None` looks until the time for it is over.
    pub max_attempts: Option<u32>,
    /// Asked after each wait. `None` always goes on.
    pub should_continue: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// The ids other sessions have taken, read again for each look.
    pub claimed_session_ids: Option<Arc<dyn Fn() -> HashSet<String> + Send + Sync>>,
}

/// `SessionHistoryParseResult`, whose usage holds only what the lines told.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SessionReading {
    pub usage: Option<SessionUsagePatch>,
    pub events: Vec<SessionEvent>,
    pub activity: Option<Activity>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
}

/// One bounded part of a conversation, and where the next starts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscriptWindow {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
    /// Handed back as it is for the next part. The walk ends when it reaches `total_bytes` or stops moving.
    pub next_byte_offset: u64,
    pub total_bytes: u64,
    /// Where the first whole line starts.
    pub first_byte_offset: u64,
    /// One past the last whole line.
    pub end_byte: u64,
}

impl ParsedTranscriptWindow {
    /// The answer for a conversation that has no file.
    pub const fn without_source(start_byte: u64) -> Self {
        Self {
            entries: Vec::new(),
            source_path: None,
            next_byte_offset: start_byte,
            total_bytes: 0,
            first_byte_offset: start_byte,
            end_byte: start_byte,
        }
    }
}

/// What a conversation's file is found by. The id wins over the path, which may be an old one.
#[derive(Debug, Clone, Copy, Default)]
pub struct TranscriptSource<'a> {
    pub transcript_path: Option<&'a str>,
    pub agent_session_id: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub place: Option<&'a CliPlace>,
}

/// The tokens of one turn of a subagent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentUsageTurn {
    pub turn_uuid: String,
    pub subagent_id: String,
    pub agent_type: Option<String>,
    pub spawn_depth: Option<u32>,
    pub parent_tool_use_id: Option<String>,
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
}

/// The turn that made a call which started a subagent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSpawnLink {
    pub tool_use_id: String,
    pub turn_uuid: String,
}

/// Tells whether a session's subagents wrote anything, without reading what.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentTranscriptSignature {
    pub file_count: usize,
    pub total_size: u64,
    pub max_mtime_ms: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSubagentUsage {
    /// False when the session has no conversations of subagents.
    pub directory_present: bool,
    /// False when one could not be read to its end. The turns are still good, and the caller asks again later.
    pub complete: bool,
    pub source_path: String,
    pub turns: Vec<SubagentUsageTurn>,
    pub spawn_links: Vec<SubagentSpawnLink>,
}

/// The file on an SSH host that lists an agent's sessions.
#[derive(Debug, Clone)]
pub struct RemoteTranscriptIndex {
    pub path: String,
    /// The folder the sessions are asked for, as the host writes it.
    pub folder: String,
    /// The ids of the sessions in a folder, from the text of the file.
    pub session_ids_in: fn(text: &str, folder: &str) -> Vec<String>,
}

/// A model or an effort level the user picked while the agent runs: `SettingsChangeSpec`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SettingsChangeSpec<'a> {
    pub model: Option<&'a str>,
    pub model_changed: bool,
    pub effort: Option<&'a str>,
    pub effort_changed: bool,
}

/// The app's MCP server for a run that may search: `AnswerFromContextOptions.retrieval`.
#[derive(Clone)]
pub struct Retrieval {
    pub url: String,
    pub token: String,
}

/// Is given what an agent does while it answers.
pub type OnAnswerEvent = Box<dyn FnMut(AnswerStreamEvent) + Send>;

/// How a question is asked: the members of `AnswerFromContextOptions` these adapters read, and the model. None of
/// their CLIs reports what a run cost, so there is no `onUsage`.
#[derive(Default)]
pub struct AnswerOptions {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub retrieval: Option<Retrieval>,
    pub on_event: Option<OnAnswerEvent>,
    /// A folder of this run alone, for what it hands on by path.
    pub run_directory: Option<String>,
}

/// Why a run of a CLI without a terminal gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error(transparent)]
    Target(#[from] WslFactsError),
    #[error(transparent)]
    Directory(#[from] AnswerDirectoryError),
    /// What the run needs could not be written.
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Run(#[from] CliPrintError),
}
