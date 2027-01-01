//! What an adapter reads and reports while its agent runs.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{
    AgentAccountKind, Is, Number, OrUnknown, PermissionMode, RateLimitWindow, Secret,
    SessionUsageCost, SessionUsageModel, ShellPaneOwner, SpawnRemote, StoredCliTarget,
};

string_enum! {
    pub enum SubmissionContextCommandInjectionMode {
        CommandMatch = "command-match",
        Submitted = "submitted",
    }
}

/// Discriminated union for verification context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum SubmissionContext {
    Paste,
    CommandInjection {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent_session_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        /// Where the session's CLI runs when it is not this machine (a WSL distro): its transcript
        /// is there.
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        cli_target: Option<Option<StoredCliTarget>>,
        /// The transcript path the agent reported for this conversation (the session row's
        /// `transcript_path`).
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        transcript_path: Option<Option<String>>,
        /// Wall-clock timestamp (ms since epoch) of the most recent Enter write that this verifier
        /// should match against.
        #[serde(skip_serializing_if = "Option::is_none")]
        sent_at: Option<Number>,
        /// How strongly this command's delivery may be confirmed.
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<SubmissionContextCommandInjectionMode>,
    },
}

string_enum! {
    /// Context type for `getSubmissionVerifier()` parameter.
    pub enum SubmissionContextType {
        Paste = "paste",
        CommandInjection = "command-injection",
    }
}

/// How to export a transcript on an SSH host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTranscriptSnapshot {
    /// The CLI, as the host's shell finds it.
    pub file: String,
    pub args: Vec<String>,
    /// The folder on the host it runs in.
    pub cwd: String,
    /// Where the copy goes, in this computer's mirror of the host's home.
    pub local_path: String,
}

/// A transcript whose name only the host can say: the CLI puts a timestamp in it that the session's
/// id does not give.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTranscriptSearch {
    /// The folder to search, as the path its reader builds in this computer's mirror of the host's
    /// home.
    pub directory: String,
    /// How many levels of subfolders below `directory` are searched.
    pub depth: Number,
    /// The source of a regular expression, tested against a file's name.
    pub file_name: String,
    /// Where the copy goes on this computer, under a name the agent's own readers match.
    pub local_path: String,
}

/// A transcript file by its path, or the search that finds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RemoteTranscriptFile {
    Path(String),
    RemoteTranscriptSearch(RemoteTranscriptSearch),
}

/// A folder on the host to copy before the agent starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteResumeSeed {
    /// The folder to copy, as this computer names it.
    pub source: String,
    /// Where the copy goes, as this computer names it.
    pub target: String,
}

string_enum! {
    /// What `sessions.openHistoryView` did.
    pub enum HistoryViewOpenResult {
        Opened = "opened",
        Unsupported = "unsupported",
        NotFullscreen = "not-fullscreen",
        NotRunning = "not-running",
        DidNotOpen = "did-not-open",
        UnrecognizedView = "unrecognized-view",
    }
}

string_enum! {
    pub enum AgentStartupScreen {
        BypassWarning = "bypass_warning",
        TrustPrompt = "trust_prompt",
        /// The agent found an MCP server in the project that nobody has answered for.
        McpApproval = "mcp_approval",
        HooksReview = "hooks_review",
        ModelMigration = "model_migration",
        SignIn = "sign_in",
    }
}

string_enum! {
    pub enum ProgramStatusState {
        Idle = "idle",
        Working = "working",
        Blocked = "blocked",
        Done = "done",
        Error = "error",
    }
}

string_enum! {
    pub enum ProgramStatusFactsWorking {
        Yes = "yes",
        No = "no",
        NoRecords = "no_records",
    }
}

string_enum! {
    pub enum ProgramStatusFactsLastScreen {
        BypassWarning = "bypass_warning",
        TrustPrompt = "trust_prompt",
        McpApproval = "mcp_approval",
        HooksReview = "hooks_review",
        ModelMigration = "model_migration",
        SignIn = "sign_in",
        StartupDialog = "startup_dialog",
        Blocked = "blocked",
        Done = "done",
        Idle = "idle",
        Working = "working",
        Error = "error",
        Unknown = "unknown",
    }
}

/// What a CLI's own status records said over a session's whole life
/// (`StreamOutputParser.statusFacts`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramStatusFacts {
    /// Whether a turn ever ran, by the session's own records: `yes` once one read `working`, `no`
    /// when some were read and none did, a startup dialog's included, and `no_records` when none
    /// was read, which proves nothing unless the CLI writes one for every turn
    /// (`streamOutput.recordsEveryTurn`).
    pub working: ProgramStatusFactsWorking,
    /// The newest screen a record named: a startup dialog (`startup_dialog` for one with no name
    /// here), or the session's own state.
    pub last_screen: ProgramStatusFactsLastScreen,
}

/// What one SessionStart hook says (`AdapterRuntimeStrategy.statusFile.parseSessionStart`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStartReport {
    /// The conversation id the hook names.
    pub agent_session_id: String,
    /// The hook moved the terminal's conversation to that id, rather than reporting a session
    /// launched fresh.
    pub moves_conversation: bool,
    /// The hook's session is the agent CLI's own background session, which the task's PTY does not
    /// own.
    pub in_background_session: bool,
    /// The transcript file the hook names for that conversation, when the payload carries one and
    /// was read whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsagePatchContextWindow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_percentage: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_tokens: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_tokens: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_input_tokens: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_output_tokens: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window_size: Option<Number>,
}

/// A usage report merged into a session's usage (`UsageAccumulator.setSessionUsage`): any subset of
/// its fields, and any subset of the context window, since the merge spreads the report's window
/// over the session's.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsagePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<SessionUsageCost>,
    /// Cumulative count of completed tool calls for the session across its runs: this run's, from
    /// the main-process accumulator, plus its earlier records' (every resume is a new record).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_count: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<SessionUsageModel>,
    /// Agent-reported session ID (from status.json).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// A conversation id the status write names that main adopts only as a first capture: while the
    /// session holds no agent session id, never as a change to one it holds (capture source
    /// `status_first`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_capture_session_id: Option<String>,
    /// Absolute path to the agent's own cumulative transcript (Claude's session JSONL, surfaced
    /// from status.json `transcript_path`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    /// Optional plan/usage windows reported by the agent (e.g. Claude's 5h session and 7d weekly).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limits: Option<Vec<RateLimitWindow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<SessionUsagePatchContextWindow>,
}

/// A pause before the next keys of an exit sequence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitSequencePause {
    pub delay_ms: Number,
}

/// One step of an agent's exit sequence: keys to write, or a pause before the keys after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExitSequenceStep {
    Keys(String),
    Pause(ExitSequencePause),
}

string_enum! {
    /// Who resumed a session (`SpawnSessionInput.resumedBy`): a person, or Kangentic itself.
    pub enum SessionResumer {
        User = "user",
        Recovery = "recovery",
    }
}

string_enum! {
    /// What started a session, as a launch failure report tags it.
    pub enum LaunchStartPath {
        Board = "board",
        Resume = "resume",
        CommandTerminal = "command_terminal",
        Workflow = "workflow",
        Phone = "phone",
        StartupRecovery = "startup_recovery",
        Retry = "retry",
        Open = "open",
        PhoneOpen = "phone_open",
        Agent = "agent",
        DesignAgent = "design_agent",
        ShellPane = "shell_pane",
    }
}

string_enum! {
    /// How a launch handed the agent its opening prompt, for the session-id report: on its command
    /// line, typed in once it was ready, or none at all.
    pub enum OpeningPromptDelivery {
        CommandLine = "command_line",
        Typed = "typed",
        None = "none",
    }
}

string_enum! {
    /// How a fresh launch got the agent's conversation id before it ran, for the session-id report.
    pub enum SessionIdCreationOutcome {
        Ok = "ok",
        Failed = "failed",
        Timeout = "timeout",
        NoId = "no_id",
        Aborted = "aborted",
        NotAsked = "not_asked",
    }
}

/// What an agent CLI's `createSessionId` answered: the id it created, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SessionIdCreation {
    Ok { agent_session_id: String },
    Failed { agent_session_id: () },
    Timeout { agent_session_id: () },
    NoId { agent_session_id: () },
    NotAsked { agent_session_id: () },
}

string_enum! {
    /// Whether an agent's session store exists (`sessionId.storeEvidence`).
    pub enum SessionIdStoreEvidence {
        Present = "present",
        Absent = "absent",
        Unknown = "unknown",
    }
}

string_enum! {
    /// Whether an agent's CLI holds a login (`sessionId.loginEvidence`).
    pub enum SessionIdLoginEvidence {
        SignedIn = "signed_in",
        SignedOut = "signed_out",
        Unknown = "unknown",
    }
}

string_enum! {
    /// Whether an agent's hook layer loaded in a session (`sessionId.hookLoadEvidence`).
    pub enum SessionIdHookLoadEvidence {
        Events = "events",
        Setup = "setup",
        None = "none",
        Replaced = "replaced",
        Unknown = "unknown",
    }
}

string_enum! {
    /// Whether a session's command passed hooks its agent confirmed it trusts
    /// (`AgentParser.takeSpawnHookTrust`), read by an agent that asks its CLI before it passes
    /// hooks (Codex).
    pub enum SpawnHookTrust {
        Confirmed = "confirmed",
        NotConfirmed = "not_confirmed",
        ReadFailed = "read_failed",
        Unread = "unread",
        Stale = "stale",
        SetupFailed = "setup_failed",
        NoHooks = "no_hooks",
    }
}

string_enum! {
    /// Which major's activity plugin a spawn's command wired (`AgentParser.takeSpawnPluginMajor`),
    /// for an agent whose majors take different plugins: `1` or `2`, or `none` when it wired none
    /// (a remote server, no events pipeline).
    pub enum SpawnPluginMajor {
        N1 = "1",
        N2 = "2",
        None = "none",
    }
}

string_enum! {
    /// Where a launch's choice of terminal renderer came from, for an agent with more than one: a
    /// variable in the app's own environment, any setting in the agent's files that decides it, or
    /// what the app chooses when nobody did.
    pub enum RendererChoiceSource {
        Environment = "environment",
        Settings = "settings",
        Default = "default",
    }
}

/// What the session layer knew about a spawn when it asks whether a startup screen waits on the
/// user (`AgentAdapter.startupScreenWaitsOnUser`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupScreenFacts {
    #[serde(deserialize_with = "required")]
    pub hook_trust: Option<SpawnHookTrust>,
}

string_enum! {
    /// What came of recording folder trust ahead of a spawn (`AgentParser.takeSpawnFolderTrust`),
    /// for an agent whose CLI asks about a folder it has no answer for (Codex).
    pub enum SpawnFolderTrust {
        Written = "written",
        AlreadyTrusted = "already_trusted",
        AlreadyUntrusted = "already_untrusted",
        UntrustedRoot = "untrusted_root",
        QuoteInPath = "quote_in_path",
        WriteFailed = "write_failed",
        Unknown = "unknown",
    }
}

string_enum! {
    /// Which read of `sessionId.hookLoadEvidence` this is: at the capture window, or when the
    /// outcome settles.
    pub enum SessionIdHookLoadPhase {
        Window = "window",
        Outcome = "outcome",
    }
}

string_enum! {
    pub enum ResumeEvidenceSummaryTurns {
        Yes = "yes",
        No = "no",
    }
}

string_enum! {
    pub enum ResumeEvidenceSummaryAgentReport {
        Status = "status",
        SessionStart = "session_start",
        None = "none",
    }
}

string_enum! {
    pub enum ResumeEvidenceSummaryTranscript {
        OnDisk = "on_disk",
        Missing = "missing",
        NotReported = "not_reported",
        Unknown = "unknown",
    }
}

string_enum! {
    pub enum ResumeEvidenceSummaryCwd {
        Same = "same",
        Moved = "moved",
        Unknown = "unknown",
    }
}

/// What the resume check (`src/main/transition-engine/resume-conversation-guard.ts`) read before a
/// resume, as fixed values a launch report can send, never a path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeEvidenceSummary {
    pub turns: ResumeEvidenceSummaryTurns,
    pub agent_report: ResumeEvidenceSummaryAgentReport,
    pub transcript: ResumeEvidenceSummaryTranscript,
    pub cwd: ResumeEvidenceSummaryCwd,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<ResumeAccountMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_folder: Option<ResumeTranscriptFactsFolder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_messages: Option<ResumeTranscriptFactsMessages>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gone_check: Option<ConversationGoneRefusal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_end: Option<ResumedSessionEnd>,
}

string_enum! {
    /// How the session a resume continues had ended, as its record says (`status`, `suspended_by`
    /// and `exit_code`).
    pub enum ResumedSessionEnd {
        PausedUser = "paused_user",
        PausedSystem = "paused_system",
        PausedAuto = "paused_auto",
        PausedLowMemory = "paused_low_memory",
        Paused = "paused",
        ExitedOk = "exited_ok",
        ExitedError = "exited_error",
        Exited = "exited",
        Orphaned = "orphaned",
        Running = "running",
        Queued = "queued",
    }
}

string_enum! {
    /// Which step of an adapter's proof that a conversation is gone found no proof
    /// (`AgentAdapter.proveConversationGone`), as a fixed word.
    pub enum ConversationGoneRefusal {
        NoPath = "no_path",
        RecordedPath = "recorded_path",
        RunningHome = "running_home",
        OtherHome = "other_home",
        RootUnreadable = "root_unreadable",
        NoRoot = "no_root",
        Error = "error",
    }
}

/// An adapter's proof that a conversation is gone, with the step that refused when it is not
/// proven.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ConversationGoneAnswer {
    Gone {
        gone: Is<true>,
    },
    NotGone {
        gone: Is<false>,
        refused_by: ConversationGoneRefusal,
    },
}

string_enum! {
    pub enum ResumeTranscriptFactsFolder {
        Cwd = "cwd",
        Other = "other",
        Unknown = "unknown",
    }
}

string_enum! {
    pub enum ResumeTranscriptFactsMessages {
        Yes = "yes",
        No = "no",
        Unknown = "unknown",
    }
}

/// What an adapter says of a transcript on disk, for a resume's report
/// (`AgentAdapter.describeResumeTranscript`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResumeTranscriptFacts {
    pub folder: ResumeTranscriptFactsFolder,
    pub messages: ResumeTranscriptFactsMessages,
}

string_enum! {
    /// Whether a resume runs on the account its conversation was written on (`resumeAccountMatch`).
    pub enum ResumeAccountMatch {
        Same = "same",
        Changed = "changed",
        None = "none",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpawnSessionInputRestoredGrid {
    pub cols: Number,
    pub rows: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnSessionInput {
    /// Caller-provided session ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub task_id: String,
    pub project_id: String,
    pub command: String,
    pub cwd: String,
    /// What started this session.
    pub start_path: LaunchStartPath,
    /// How the opening prompt reaches the agent, where the spawn knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening_prompt: Option<OpeningPromptDelivery>,
    /// How the launch got the agent's conversation id before it ran, where the spawn knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id_creation: Option<SessionIdCreationOutcome>,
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
    /// Human-readable agent name for diagnostic logs (e.g. "claude", "gemini").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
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
    /// Where the launch's choice of renderer came from. A start that stalls reports it as
    /// `renderer_from`. Missing for an agent that does not say.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub renderer_from: Option<Option<RendererChoiceSource>>,
}
