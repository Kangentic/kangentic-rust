//! What the renderer's calls take and answer, where the original writes the shape in place.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{
    AgentAccountKind, DevSeedKnowledgeGraphRealResult, DevSeedKnowledgeGraphRealUnavailable,
    ExitSequenceStep, ExternalSource, Number, OrUnknown, PermissionMode, RendererChoiceSource,
    ResumeEvidenceSummary, Secret, SessionResumer, ShellPaneOwner, SpawnRemote,
    SpawnSessionInputRestoredGrid, StoredCliTarget, TaskRunMode, TranscriptDeltaResponse,
    TranscriptGetResponse, TranscriptUnchangedResponse,
};

/// The `options` of `dev.seedKnowledgeGraph`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_count: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunks_per_document: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embedding_backlog: Option<Number>,
}

/// The `options` of `dev.seedKnowledgeGraphReal`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphRealOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_limit: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embedding_backlog: Option<Number>,
}

/// What `dev.seedKnowledgeGraphReal` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DevSeedKnowledgeGraphRealOutcome {
    DevSeedKnowledgeGraphRealResult(DevSeedKnowledgeGraphRealResult),
    DevSeedKnowledgeGraphRealUnavailable(DevSeedKnowledgeGraphRealUnavailable),
}

/// The `crop` of `localArtifacts.copyPicture`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LocalArtifactsCopyPictureCrop {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// The `input` of `attachments.add`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachmentsAddInput {
    pub task_id: String,
    pub filename: String,
    pub data: String,
    pub media_type: String,
}

/// The `input` of `sessions.spawn`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsSpawnInput {
    pub project_id: String,
    pub task_id: String,
    /// Human-readable agent name for diagnostic logs (e.g. "claude", "gemini").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    /// Caller-provided session ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub command: String,
    pub cwd: String,
    /// True when this is a fresh launch and `agentSessionId` was minted for it before it ran
    /// (`resolveFreshAgentSessionId`), never for a resume.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minted_agent_session_id: Option<bool>,
    /// The agent CLI's version as detection read it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_cli_version: Option<Option<String>>,
    /// The CLI path the command builder was handed (after `resolveShimLaunch`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_cli_path: Option<Option<String>>,
    /// What the resume check read before this resume (`assessResumeConversationWithEvidence`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub resume_evidence: Option<Option<ResumeEvidenceSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, Secret>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_output_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events_output_path: Option<String>,
    /// True when this session's command resumes an earlier conversation, whether or not it also
    /// carries a prompt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resuming: Option<bool>,
    /// Who started a resuming session, when it was not a person: `'recovery'`, Kangentic after a
    /// quit, a crash or a pty host loss.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumed_by: Option<SessionResumer>,
    /// True for ephemeral command terminal sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transient: Option<bool>,
    /// Set for a workflow's own agent (transient, never a Command Terminal).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub workflow_id: Option<Option<String>>,
    /// Set for a shell pane (transient, no agent, never a Command Terminal).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub shell_for: Option<Option<ShellPaneOwner>>,
    /// Set for a Design agent: the task it designs for (transient, hidden, never a Command
    /// Terminal).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub design_agent_for: Option<Option<String>>,
    /// For a resumed Design agent, how long its last turn took (`Session.designAgentLastTurnMs`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub design_agent_last_turn_ms: Option<Option<Number>>,
    /// The `KANGENTIC_TASK_ID` the PTY is tagged with, when it is not `taskId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_tag: Option<String>,
    /// For a transient session, its durable Command Terminal slot (`slot-1`, ...), as
    /// `startCommandTerminal` allocated it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command_terminal_slot: Option<Option<String>>,
    /// For a transient session, the branch it was actually spawned on (the RESOLVED branch, after
    /// any checkout fallback).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command_terminal_branch: Option<Option<String>>,
    /// The agent account the session runs on (task #1057), so its usage is read as that account's.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub account_id: Option<Option<String>>,
    /// That account's kind, sent as the launch report's `account_kind` tag.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub account_kind: Option<Option<OrUnknown<AgentAccountKind>>>,
    /// The resolved permission mode the session spawns under, the value its record's
    /// `permission_mode` gets.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    /// Steps to write to the PTY to ask the agent to exit before it is killed (e.g. ['\x03',
    /// '/exit\r']).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_sequence: Option<Vec<ExitSequenceStep>>,
    /// Caller-owned agent session UUID.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_session_id: Option<Option<String>>,
    /// The swimlane this PTY's session is isolated to (null = the task's main session).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub isolated_swimlane_id: Option<Option<String>>,
    /// Caller-known PTY grid to spawn at, when available (e.g. a Command Terminal branch respawn
    /// reusing the still-mounted xterm's current size).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cols: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<Number>,
    /// The grid recorded on the session record this spawn replaces
    /// (`SessionRecord.last_pty_cols/rows`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restored_grid: Option<SpawnSessionInputRestoredGrid>,
    /// Start the session as already used (`Session.hasUserInput`): a resumed Command Terminal holds
    /// a conversation from its first frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_user_input: Option<bool>,
    /// The shell this session must run in, when its CLI decides it rather than the Terminal
    /// setting: `wsl -d <distro>` for a CLI installed in that distro.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Where the session's agent CLI runs when it is not this machine (a WSL distro).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cli_target: Option<Option<StoredCliTarget>>,
    /// The session runs on a remote host over SSH (#913), as resolved by the caller before the
    /// spawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<SpawnRemote>,
    /// Start the session idle rather than seeded as thinking, for a fresh task spawn that carries
    /// no prompt: an agent launched while its worktree's setup script runs, whose first prompt is
    /// typed in once the script ends, and a startup recovery that starts fresh with nothing to open
    /// on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed_idle: Option<bool>,
    /// Keep the session out of the task's view until `SessionManager.adoptSession`: no
    /// `session-changed` or other session event reaches a listener, it is not listed, not the
    /// task's live session, and not writable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden_until_adopted: Option<bool>,
    /// The agent draws its input box in the alternate screen, and any screen it shows first
    /// (Claude's approval of a new project MCP server) outside it
    /// (`AgentAdapter.firstPromptMayBeTyped` answered true for this launch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_in_alternate_screen: Option<bool>,
    /// Where the launch's choice of renderer came from.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub renderer_from: Option<Option<RendererChoiceSource>>,
}

/// The `options` of `sessions.killTransient`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SessionsKillTransientOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub respawn: Option<bool>,
}

string_enum! {
    /// What `keybindings.probeGlobal` answers.
    pub enum KeybindingsProbeGlobalResultValue {
        Available = "available",
        Taken = "taken",
        Unsupported = "unsupported",
    }
}

/// What `shell.getAvailable` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellGetAvailableResultItem {
    pub name: String,
    pub path: String,
}

/// What `shell.exec` answers.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ShellExecResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<Number>,
}

/// What `git.detect` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDetectResult {
    pub found: bool,
    #[serde(deserialize_with = "required")]
    pub path: Option<String>,
    #[serde(deserialize_with = "required")]
    pub version: Option<String>,
    pub meets_minimum: bool,
}

/// The `options` of `git.resolveRef`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitResolveRefOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch_tag: Option<bool>,
}

/// The `rect` of `window.captureRegion`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowCaptureRegionRect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

string_enum! {
    /// The `reason` of `updater.checkForUpdate`.
    pub enum UpdaterCheckForUpdateReason {
        Manual = "manual",
        Network = "network",
    }
}

/// The `options` of `mcpServer.checkConnection`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct McpServerCheckConnectionOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicit: Option<bool>,
}

/// The `input` of `backlogAttachments.add`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklogAttachmentsAddInput {
    pub backlog_task_id: String,
    pub filename: String,
    pub data: String,
    pub media_type: String,
}

/// The `input` of `backlog.importSourcesAdd`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogImportSourcesAddInput {
    pub source: OrUnknown<ExternalSource>,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The `input` of `backlog.importSourcesUpdate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklogImportSourcesUpdateInput {
    pub id: String,
    pub task_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The `input` of `workflows.updateTask`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WorkflowsUpdateTaskInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    /// The board it goes on; omitted is the workflow's home project.
    #[serde(
        rename = "projectId",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// The base branch a user explicitly chose for this task.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub base_branch: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub use_worktree: Option<Option<Number>>,
    /// Which of the two run modes the user chose (see `TaskRunMode`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_mode: Option<OrUnknown<TaskRunMode>>,
    /// The Board Profile (`kangentic.json` `profiles`) whose per-column strategy deltas this task
    /// follows as it moves across the board.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub profile_id: Option<Option<String>>,
    /// Per-task agent override set at task creation.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_override: Option<Option<String>>,
    /// Per-task model override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_override: Option<Option<String>>,
    /// Per-task effort override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort_override: Option<Option<String>>,
    /// Per-task permission mode override.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
}

/// The `entries` of `taskDetailOwnership.syncOwned`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetailOwnershipSyncOwnedEntry {
    pub project_id: String,
    pub task_id: String,
}

/// The `options` of `ssh.detectClient`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SshDetectClientOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<bool>,
}

string_enum! {
    pub enum BoardConfigGetShortcutsResultItemSource {
        Team = "team",
        Local = "local",
    }
}

/// What `boardConfig.getShortcuts` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardConfigGetShortcutsResultItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub command: String,
    pub source: BoardConfigGetShortcutsResultItemSource,
}

string_enum! {
    /// The `target` of `boardConfig.setShortcuts`.
    pub enum BoardConfigSetShortcutsTarget {
        Team = "team",
        Local = "local",
    }
}

/// What `browser.captureAndSend` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCaptureAndSendResult {
    pub file_path: String,
}

/// What `browser.getUrls` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserGetUrlsResult {
    #[serde(deserialize_with = "required")]
    pub project_default: Option<String>,
    #[serde(deserialize_with = "required")]
    pub task_override: Option<String>,
}

/// What `transcripts.get` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TranscriptsGetResult {
    TranscriptGetResponse(TranscriptGetResponse),
    TranscriptUnchangedResponse(TranscriptUnchangedResponse),
    TranscriptDeltaResponse(TranscriptDeltaResponse),
}
