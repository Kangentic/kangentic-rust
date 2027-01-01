//! Agent sessions and their records.

use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{ActivityState, Is, Number, OrUnknown, PermissionMode, SessionUsage};

/// Payload of the `task:conversationExpired` push event: a resume found that the agent had deleted
/// the conversation (Claude Code removes transcripts older than its `cleanupPeriodDays`), so the
/// spawn started a new one with a recap of the task instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationExpiredNotice {
    pub project_id: String,
    pub task_id: String,
    pub task_title: String,
    /// When the deleted conversation last ran, as a UTC ISO timestamp; null when unknown.
    #[serde(deserialize_with = "required")]
    pub last_active_at: Option<String>,
}

string_enum! {
    pub enum SessionStatus {
        Running = "running",
        Queued = "queued",
        Exited = "exited",
        Suspended = "suspended",
    }
}

string_enum! {
    /// Who reshaped the PTY. 'spawn' is the grid the PTY spawned at; the rest mirror
    /// SessionManager.resize's origin parameter ('desktop' is any renderer-driven fit, 'mobile' a
    /// paired phone's grid request, 'park' the resting-grid park for unwatched sessions).
    pub enum PtyResizeOrigin {
        Desktop = "desktop",
        Mobile = "mobile",
        Park = "park",
        Spawn = "spawn",
    }
}

/// What a shell pane belongs to (#1302): a task, or a Command Terminal's slot in a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ShellPaneOwner {
    Task { task_id: String },
    CommandTerminal { slot: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    #[serde(deserialize_with = "required")]
    pub pid: Option<Number>,
    pub status: SessionStatus,
    pub shell: String,
    pub cwd: String,
    pub started_at: String,
    #[serde(deserialize_with = "required")]
    pub exit_code: Option<Number>,
    /// True when this session was spawned as a resume of a previous session.
    pub resuming: bool,
    /// True for ephemeral command terminal sessions (no task association, no DB persistence).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transient: Option<bool>,
    /// Set on a workflow's own agent: a transient session that is no Command Terminal.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub workflow_id: Option<Option<String>>,
    /// Set on a shell pane's session (#1302): a plain shell beside a task's agent or a Command
    /// Terminal's, transient and running no agent.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub shell_for: Option<Option<ShellPaneOwner>>,
    /// Set on a Design agent's session (#1370): the task whose Artifacts view it designs for.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub design_agent_for: Option<Option<String>>,
    /// For a transient session, the durable Command Terminal SLOT id (`slot-1`, ...) main allocated
    /// at spawn (honoring the slot a desktop window asked for).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command_terminal_slot: Option<Option<String>>,
    /// For a transient session, the branch it was spawned on (the RESOLVED branch, after any
    /// checkout fallback).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command_terminal_branch: Option<Option<String>>,
    /// For a transient session, its name: the one the user gave it, else the one auto-derived from
    /// its first prompt.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command_terminal_label: Option<Option<String>>,
    /// The user renamed this Command Terminal (or cleared its name), so the namer never names it: a
    /// manual name always wins over the auto-derived one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_terminal_named_by_user: Option<bool>,
    /// This Command Terminal is ending only to start again in its own slot, on its conversation (a
    /// move to another account, task #1200).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_terminal_respawn: Option<bool>,
    /// Someone typed, pasted or sent something into this session's terminal
    /// (`writeCarriesUserContent`, src/main/pty/terminal-input-content.ts), or it resumed a
    /// conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_user_input: Option<bool>,
    /// A Design agent's start met a screen it waits on a person for, such as a sign-in or a folder
    /// trust prompt, so the Artifacts view shows its bar before any message reached it, and the
    /// Artifacts button says it waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_stalled: Option<bool>,
    /// A start has waited two minutes, and its shell has still not run the agent's command. The card
    /// then says the agent is starting, even where the model's name is already known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_slow: Option<bool>,
    /// The agent a Design agent's session runs, which Settings may have changed since.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub design_agent_name: Option<Option<String>>,
    /// When a Design agent's running turn began (UTC ISO).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design_agent_turn_started_at: Option<String>,
    /// How long a Design agent's last turn took, finished, interrupted or failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design_agent_last_turn_ms: Option<Number>,
    /// The permission mode it spawned under.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    /// Why this row's start never reached an agent, so the card can say so.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub start_blocked_reason: Option<Option<OrUnknown<StartBlockedReason>>>,
    /// Who paused this row, as its record's `suspended_by` says, so the card can tell an idle pause
    /// from a held one.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub suspended_by: Option<Option<OrUnknown<SuspendedBy>>>,
    /// Parallel-session discriminator for the terminal badge.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub isolated_swimlane_id: Option<Option<String>>,
    /// Agent-reported session ID (the value passed to `--resume`).
    #[serde(deserialize_with = "required")]
    pub agent_session_id: Option<String>,
    /// The agent account the session runs on (task #1057), so its context bar draws that account's
    /// rate limits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

string_enum! {
    pub enum SessionRecordStatus {
        Running = "running",
        Queued = "queued",
        Suspended = "suspended",
        Exited = "exited",
        Orphaned = "orphaned",
    }
}

string_enum! {
    /// Who suspended a session.
    pub enum SuspendedBy {
        User = "user",
        System = "system",
        Auto = "auto",
        LowMemory = "low_memory",
    }
}

string_enum! {
    /// Why a start never reached an agent.
    pub enum StartBlockedReason {
        /// The shell ran, and the agent never reported that it started.
        NeverStarted = "never-started",
        /// The folder the agent starts in is gone.
        FolderMissing = "folder-missing",
        /// The task's worktree is gone. Resume recreates it.
        WorktreeMissing = "worktree-missing",
        /// The task's worktree folder on its SSH host is not provably the task's, so Resume is refused.
        WorktreeTaken = "worktree-taken",
        /// The terminal itself could not start.
        SpawnFailed = "spawn-failed",
        /// The command is too long for its shell, or for a `.cmd` shim the launch could not read past.
        PromptTooLong = "prompt-too-long",
        /// A `.cmd` shim the launch could not read past, whose arguments hold an operator cmd would act on.
        ShimUnreadable = "shim-unreadable",
        /// An SSH host refused the start because a terminal of the task still runs there.
        HostTerminalLive = "host-terminal-live",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub task_id: String,
    pub session_type: String,
    /// Parallel-session discriminator.
    #[serde(deserialize_with = "required")]
    pub isolated_swimlane_id: Option<String>,
    /// The worktree HEAD an isolated column's session started on (task #952).
    #[serde(deserialize_with = "required")]
    pub start_head_sha: Option<String>,
    #[serde(deserialize_with = "required")]
    pub agent_session_id: Option<String>,
    pub command: String,
    pub cwd: String,
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<String>,
    #[serde(deserialize_with = "required")]
    pub prompt: Option<String>,
    pub status: OrUnknown<SessionRecordStatus>,
    #[serde(deserialize_with = "required")]
    pub exit_code: Option<Number>,
    pub started_at: String,
    #[serde(deserialize_with = "required")]
    pub suspended_at: Option<String>,
    #[serde(deserialize_with = "required")]
    pub exited_at: Option<String>,
    #[serde(deserialize_with = "required")]
    pub suspended_by: Option<OrUnknown<SuspendedBy>>,
    /// When this FRESH launch was found never to have started (UTC ISO).
    #[serde(deserialize_with = "required")]
    pub launch_failed_at: Option<String>,
    /// When the fresh launch that minted this record's `agent_session_id` ended with its CLI never
    /// run (UTC ISO): no typed line ran and no sign the agent started, or it was still queued, or
    /// its terminal never started.
    #[serde(deserialize_with = "required")]
    pub agent_never_ran_at: Option<String>,
    /// When this RESUME's CLI said its conversation does not exist, for a conversation that had
    /// turns and whose recorded transcript is confirmed missing (UTC ISO, Sentry DESKTOP-7D).
    #[serde(deserialize_with = "required")]
    pub conversation_missing_at: Option<String>,
    /// The column a queued RESUME was written for, while its command has not run.
    #[serde(deserialize_with = "required")]
    pub prompt_owed_swimlane_id: Option<String>,
    /// The column messages a queued start still has to TYPE at its agent, and the column that sent
    /// them, as JSON (`src/main/transition-engine/owed-messages.ts`).
    #[serde(deserialize_with = "required")]
    pub owed_messages: Option<String>,
    /// When this start was queued (UTC ISO), until its agent starts.
    #[serde(deserialize_with = "required")]
    pub queued_at: Option<String>,
    /// Why this record's start never reached an agent, so a restart can still show it.
    #[serde(deserialize_with = "required")]
    pub start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
    #[serde(deserialize_with = "required")]
    pub total_cost_usd: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub total_input_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub total_output_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub model_display_name: Option<String>,
    /// Context occupancy the session last reported (the card's percent), captured with the other
    /// metrics.
    #[serde(deserialize_with = "required")]
    pub used_percentage: Option<Number>,
    /// Model the session was spawned or resumed with (the `--model` flag value; null = agent
    /// default / no flag).
    #[serde(deserialize_with = "required")]
    pub applied_model: Option<String>,
    /// Effort/reasoning level the session was spawned or resumed with (the `--effort` flag value;
    /// null = agent default).
    #[serde(deserialize_with = "required")]
    pub applied_effort: Option<String>,
    #[serde(deserialize_with = "required")]
    pub total_duration_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub tool_call_count: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub lines_added: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub lines_removed: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub files_changed: Option<Number>,
    /// JSON-encoded `PerToolStat[]`.
    #[serde(deserialize_with = "required")]
    pub tool_breakdown: Option<String>,
    /// Context compactions during this record's CLI run (PreCompact hooks).
    pub compaction_count: Number,
    /// The PTY grid this session last had: its spawn grid, then every applied resize except a
    /// phone's.
    #[serde(deserialize_with = "required")]
    pub last_pty_cols: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub last_pty_rows: Option<Number>,
    /// When a transcript read for this record's per-tool Tokens estimates answered and gave it
    /// nothing to keep (no estimates in its window, or none matching a stored row), as a UTC ISO
    /// timestamp.
    #[serde(deserialize_with = "required")]
    pub result_tokens_read_at: Option<String>,
    /// The transcript path the agent reported for this session (Claude's status line), written when
    /// it changes.
    #[serde(deserialize_with = "required")]
    pub transcript_path: Option<String>,
    /// Where the session's agent CLI ran when it was not this machine, as JSON (`StoredCliTarget`):
    /// a WSL distro.
    #[serde(deserialize_with = "required")]
    pub cli_target: Option<String>,
    /// The agent account the session ran on (`AgentAccount.id`, task #1057).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub account_id: Option<Option<String>>,
    /// Where the session's open turn began in its transcript, as JSON (`StoredTurnPosition`):
    /// written when a turn starts and cleared when its turn end takes it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub open_turn: Option<Option<String>>,
    /// The turn a restart cut off before its Stop, carried in by the recovery resume that started
    /// this record, as JSON (`CarriedOwnerTurn`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub carried_owner_turn: Option<Option<String>>,
}

/// Per-tool aggregate captured at session exit/suspend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerToolStat {
    pub tool_name: String,
    pub call_count: Number,
    /// Sum of (ToolEnd.ts - matching ToolStart.ts) over paired calls that did not wait on the user.
    pub total_duration_ms: Number,
    /// Count of `interrupted` events (PostToolUseFailure).
    pub interrupted_count: Number,
    /// Optional - calls that paused for the user's answer or approval, a subset of `callCount +
    /// interruptedCount`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waited_count: Option<Number>,
    /// Optional - reserved for adapters that report REAL per-tool cost and token usage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<Number>,
    /// Optional ESTIMATE of the tokens this tool's results added to the main conversation's
    /// context, summed over its calls, from the size of each result in the agent's transcript.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_tokens: Option<Number>,
}

/// Record of a cross-agent context handoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandoffRecord {
    pub id: String,
    pub task_id: String,
    #[serde(deserialize_with = "required")]
    pub from_session_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub to_session_id: Option<String>,
    pub from_agent: String,
    pub to_agent: String,
    pub trigger: String,
    /// Absolute path to the source agent's native session history file, or null if unavailable.
    #[serde(deserialize_with = "required")]
    pub session_history_path: Option<String>,
    pub created_at: String,
}

string_enum! {
    /// Outcome of one `kangentic_send_session_message` ATTEMPT.
    pub enum SentSessionMessageStatus {
        Delivered = "delivered",
        Queued = "queued",
        Refused = "refused",
        Failed = "failed",
        Held = "held",
        DeliveredFromHold = "delivered_from_hold",
        Cleared = "cleared",
    }
}

string_enum! {
    /// Which of a task's agents a sent message was for: its own agent, which writes its code, or
    /// its Design agent, which draws its designs (#1449).
    pub enum SentSessionMessageAgent {
        Task = "task",
        Design = "design",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SessionResizeResultHeld {
    pub cols: Number,
    pub rows: Number,
}

/// What main answers a `sessions.resize`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResizeResult {
    pub cols_changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<SessionResizeResultHeld>,
}

/// One message sent into a session via `kangentic_send_session_message`, by another agent or by a
/// human steering it directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentSessionMessage {
    pub id: String,
    /// The session that RECEIVED the message.
    #[serde(deserialize_with = "required")]
    pub session_id: Option<String>,
    /// The task the message was for: the receiving session's, or the one it was held against.
    pub task_id: String,
    /// Which of the task's agents it was for.
    pub agent: OrUnknown<SentSessionMessageAgent>,
    #[serde(deserialize_with = "required")]
    pub caller_session_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub caller_task_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub caller_project_id: Option<String>,
    pub message: String,
    /// The attempt's outcome, not just its successes: `delivered` (sent straight through), `queued`
    /// (held for the next idle transition), `refused` (a guard rejected it - no turn produced), or
    /// `failed` (delivery threw; whether a turn was produced is unknown).
    pub status: OrUnknown<SentSessionMessageStatus>,
    /// Refusal or failure detail.
    #[serde(deserialize_with = "required")]
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session_id: String,
    /// Every agent's spend on the task: its own conversations plus its Design agent's.
    pub total_cost_usd: Number,
    /// The Design agent's share of `totalCostUsd` (#1453).
    pub design_agent_cost_usd: Number,
    pub total_input_tokens: Number,
    pub total_output_tokens: Number,
    pub model_display_name: String,
    pub duration_ms: Number,
    pub tool_call_count: Number,
    /// Lifetime context compactions across the task's sessions (SUM of per-run counts).
    pub compaction_count: Number,
    pub lines_added: Number,
    pub lines_removed: Number,
    pub files_changed: Number,
    pub task_created_at: String,
    pub started_at: String,
    #[serde(deserialize_with = "required")]
    pub exited_at: Option<String>,
    #[serde(deserialize_with = "required")]
    pub exit_code: Option<Number>,
    /// Per-tool breakdown merged by tool name over the same records `toolCallCount` sums, so the
    /// table adds up to the count.
    pub tool_breakdown: Vec<PerToolStat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SessionDisplayState {
    None,
    Preparing {
        label: String,
    },
    Initializing {
        label: String,
    },
    Queued,
    Running {
        activity: ActivityState,
        #[serde(deserialize_with = "required")]
        usage: Option<SessionUsage>,
    },
    Suspended {
        #[serde(skip_serializing_if = "Option::is_none")]
        start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        suspended_by: Option<OrUnknown<SuspendedBy>>,
    },
    Exited {
        exit_code: Number,
        #[serde(skip_serializing_if = "Option::is_none")]
        start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
    },
}

/// A task in the line for an agent slot, across projects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueTask {
    /// Null for a slot a restart is keeping, which has no session for a moment.
    #[serde(deserialize_with = "required")]
    pub session_id: Option<String>,
    pub task_id: String,
    pub project_id: String,
    pub project_name: String,
    /// Null for a session with no task of its own, a Command Terminal.
    #[serde(deserialize_with = "required")]
    pub title: Option<String>,
    #[serde(deserialize_with = "required")]
    pub display_id: Option<Number>,
}

/// A column with an agent limit and tasks waiting in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueColumnLine {
    pub project_id: String,
    pub swimlane_id: String,
    pub column_name: String,
    pub max_agents: Number,
    /// Agents holding the column's slot.
    pub holders: Vec<QueueTask>,
    /// Tasks waiting, first in line first: the order of their cards.
    pub waiting: Vec<QueueTask>,
}

/// Who is waiting for an agent slot, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueSnapshot {
    pub columns: Vec<QueueColumnLine>,
    /// Every queued session in queue order, whatever it waits for.
    pub global: Vec<QueueTask>,
}

/// Where a spawn runs when it is on a remote host, resolved by the caller from the host's own
/// answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnRemote {
    pub host_id: String,
    /// The folder on the host the PTY starts in, verbatim: nothing here checks it exists.
    pub cwd: String,
    /// The host's login shell by program name (zsh, fish, nu, ...), which decides how a typed
    /// command is quoted.
    pub shell_name: String,
}

string_enum! {
    /// What a spawn warning (`TASK_SPAWN_WARNING`) is about.
    pub enum SpawnWarningKind {
        BaseNotRefreshed = "base-not-refreshed",
        SetupScriptFailed = "setup-script-failed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnTransientSessionInput {
    pub project_id: String,
    /// A saved prompt to send when this starts a fresh conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_prompt_id: Option<String>,
    /// The window's durable slot id (`slot-1`, `slot-2`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    /// Branch to checkout before spawning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// See `SpawnSessionInput.cols`/`rows` - the same seed-the-real-grid escape hatch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cols: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<Number>,
    /// Resume this earlier conversation (`CommandTerminalHistoryEntry`) instead of starting a fresh
    /// one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_agent_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnTransientSessionResult {
    pub session: Session,
    /// The slot main gave the terminal (`slot-N`).
    pub slot: String,
    /// The branch the terminal actually started on, after any checkout fallback.
    pub branch: String,
    /// Why the start stayed on a branch other than the one it aimed for, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout_error: Option<String>,
    /// The terminal started but delivery of its saved prompt could not be confirmed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_delivery_error: Option<bool>,
}

/// The bottom panel's Activity tab, where a session id would be.
pub const ACTIVITY_TAB: &str = "__all__";

/// A file copied to the host a terminal's session runs on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFile {
    pub path: String,
    /// The host's shell, whose quoting the pasted path takes.
    pub shell_name: String,
}

/// Input for `IPC.SESSION_INJECT_SETTINGS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInjectSettingsInput {
    pub session_id: String,
    pub agent: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub current_model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub current_effort: Option<Option<String>>,
}

/// Result of `IPC.SESSION_INJECT_SETTINGS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SessionInjectSettingsResult {
    Ok { ok: Is<true>, injected: bool },
    Failed { ok: Is<false>, reason: String },
}
