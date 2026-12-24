//! What the window knows of the sessions, and how each task's panels stand.
//!
//! The functions that keep the sessions themselves in step with the main process are in the original's
//! `session-store.ts`, which another crate ports. It works on this state through its public fields.

use indexmap::IndexMap;
use kangentic_shared_types::{
    ActivityReason, ActivityState, ArtifactsPlace, AssistantMessageTrailEntry, BrowserCrashKind,
    ChangesFileGroup, ConversationTabRequest, GitDiffScope, Number, OrUnknown, QueueSnapshot, Session,
    SessionEvent, SessionUsage, TaskDetailViewStateChangesViewMode, ViewerVersionRef,
};
use kangentic_ui_helpers_text::rate_limit_window::RateLimitSnapshot;
use serde::{Deserialize, Serialize};

use crate::open::ArtifactNotesDraft;
use crate::store::state;
use crate::{ById, Ids, Rows, Shared};

/// Whether the Changes or the Shell pane shares a task's window with the terminal, or fills it.
pub type PaneViewMode = TaskDetailViewStateChangesViewMode;

/// Asks one task's window to do something once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRequest {
    pub task_id: String,
}

/// The lines a terminal showed, so the conversation view can open at the same place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingTuiAnchor {
    pub session_id: String,
    pub visible_lines: Vec<String>,
    pub at_bottom: bool,
}

/// A tab of a finished task's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompletedTab {
    Summary,
    Changes,
    Conversation,
    Usage,
    Description,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedViewRequest {
    pub task_id: String,
    pub tab: CompletedTab,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_tab: Option<ConversationTabRequest>,
}

/// An address for a Browser pane to open. A second request for the same address has another id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserNavigateRequest {
    pub url: String,
    pub id: i64,
}

/// The version of an artifact somebody else asked the Artifacts pane to show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactsVersion {
    pub artifact_id: String,
    /// `None` is the newest.
    pub version: Option<ViewerVersionRef>,
}

/// A note that is open again for a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedNote {
    pub note_id: String,
    pub text: String,
}

/// What a person typed beside an artifact and has not sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactsTypedText {
    pub message: String,
    pub mark_text: String,
    pub editing: Option<EditedNote>,
}

impl ArtifactsTypedText {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.message.is_empty() && self.mark_text.is_empty() && self.editing.is_none()
    }
}

/// The session in one slot of a project's Command Terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransientSessionEntry {
    pub project_id: String,
    pub slot: String,
    pub session_id: String,
    pub branch: Option<String>,
}

/// An ended conversation that one slot should take up again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalResume {
    pub agent_session_id: String,
    pub nonce: u64,
}

/// A saved prompt that opens a new Command Terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalPromptLaunch {
    pub project_id: String,
    pub prompt_id: String,
}

/// Something the rail asks a Command Terminal's window to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommandTerminalWindowAction {
    Commands,
    SwitchBranch,
    ToggleChanges,
    ToggleBrowser,
    ToggleShell,
    Rename,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestedWindowAction {
    pub action: CommandTerminalWindowAction,
    pub nonce: u64,
}

/// The Command Terminal that should come to the front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalReveal {
    pub project_id: String,
    pub session_id: String,
}

state! {
    /// The sessions of every project, and the panels of every task's window.
    SessionState,
    /// The parts of [`SessionState`].
    SessionField {
        sessions: Rows<Session> = Sessions "sessions",
        /// The session that stands for each task. Built from [`Self::sessions`] with
        /// [`super::build_session_by_task_id`].
        session_by_task_id: ById<Shared<Session>> = SessionByTaskId "_sessionByTaskId",
        active_session_id: Option<String> = ActiveSessionId "activeSessionId",
        detail_task_id: Option<String> = DetailTaskId "detailTaskId",
        detail_task_initial_edit: bool = DetailTaskInitialEdit "detailTaskInitialEdit",
        task_edit_request: Option<Shared<TaskRequest>> = TaskEditRequest "taskEditRequest",
        artifacts_view_request: Option<Shared<TaskRequest>> = ArtifactsViewRequest "artifactsViewRequest",
        /// The sessions whose terminal is in a window, so the bottom panel leaves them alone.
        dialog_session_ids: Shared<Vec<String>> = DialogSessionIds "dialogSessionIds",
        remote_detail_task_ids: Shared<Vec<String>> = RemoteDetailTaskIds "remoteDetailTaskIds",
        mobile_terminal_streamed_session_ids: Shared<Vec<String>> = MobileTerminalStreamedSessionIds "mobileTerminalStreamedSessionIds",
        pending_detail_windows_project_id: Option<String> = PendingDetailWindowsProjectId "pendingDetailWindowsProjectId",
        sessions_hydrated: bool = SessionsHydrated "sessionsHydrated",
        scroll_to_event_key: Option<String> = ScrollToEventKey "scrollToEventKey",
        conversation_session_id: Option<String> = ConversationSessionId "conversationSessionId",
        conversation_tab: Option<Shared<ConversationTabRequest>> = ConversationTab "conversationTab",
        conversation_request_id: u64 = ConversationRequestId "conversationRequestId",
        scroll_to_turn_uuid: Option<String> = ScrollToTurnUuid "scrollToTurnUuid",
        pending_open_conversation: Option<String> = PendingOpenConversation "_pendingOpenConversation",
        pending_scroll_to_turn_uuid: Option<String> = PendingScrollToTurnUuid "_pendingScrollToTurnUuid",
        pending_tui_anchor: Option<Shared<PendingTuiAnchor>> = PendingTuiAnchor "pendingTuiAnchor",
        session_usage: ById<Shared<SessionUsage>> = SessionUsage "sessionUsage",
        latest_rate_limits: Option<Shared<RateLimitSnapshot>> = LatestRateLimits "latestRateLimits",
        session_first_output: ById<bool> = SessionFirstOutput "sessionFirstOutput",
        session_activity: ById<ActivityState> = SessionActivity "sessionActivity",
        session_activity_reason: ById<Shared<ActivityReason>> = SessionActivityReason "sessionActivityReason",
        session_message_trails: ById<Shared<Vec<AssistantMessageTrailEntry>>> = SessionMessageTrails "sessionMessageTrails",
        session_events: ById<Rows<SessionEvent>> = SessionEvents "sessionEvents",
        queue_snapshot: Shared<QueueSnapshot> = QueueSnapshot "queueSnapshot" or Shared::new(QueueSnapshot { columns: Vec::new(), global: Vec::new() }),
        /// The command a task's agent starts with, by task.
        pending_command_label: ById<String> = PendingCommandLabel "pendingCommandLabel",
        /// What a task's agent does while it starts, by task.
        spawn_progress: ById<String> = SpawnProgress "spawnProgress",
        pending_open_task_id: Option<String> = PendingOpenTaskId "_pendingOpenTaskId",
        pending_open_command_terminal: bool = PendingOpenCommandTerminal "_pendingOpenCommandTerminal",

        // A task window's panels. The key is a task's id, or the name of another window with the same panels.
        changes_open_tasks: Ids = ChangesOpenTasks "changesOpenTasks",
        changes_selected_file: ById<String> = ChangesSelectedFile "changesSelectedFile",
        /// Only `Staged` is kept. A file with no entry is among the other changes.
        changes_selected_group: ById<ChangesFileGroup> = ChangesSelectedGroup "changesSelectedGroup",
        changes_scope: ById<OrUnknown<GitDiffScope>> = ChangesScope "changesScope",
        changes_file_tree_width: ById<Number> = ChangesFileTreeWidth "changesFileTreeWidth",
        changes_viewed_files: ById<Ids> = ChangesViewedFiles "changesViewedFiles",
        changes_view_mode: ById<OrUnknown<PaneViewMode>> = ChangesViewMode "changesViewMode",
        divider_ratio: ById<Number> = DividerRatio "dividerRatio",
        artifacts_open_tasks: Ids = ArtifactsOpenTasks "artifactsOpenTasks",
        artifacts_selected: ById<String> = ArtifactsSelected "artifactsSelected",
        /// A link that opens in the Artifacts pane in place of a saved artifact.
        artifacts_link: ById<String> = ArtifactsLink "artifactsLink",
        artifacts_show_version: ById<Shared<ArtifactsVersion>> = ArtifactsShowVersion "artifactsShowVersion",
        artifacts_picked: ById<Shared<ArtifactsVersion>> = ArtifactsPicked "artifactsPicked",
        /// By task, then by artifact.
        artifacts_typed: ById<ById<Shared<ArtifactsTypedText>>> = ArtifactsTyped "artifactsTyped",
        artifacts_place: ById<Shared<ArtifactsPlace>> = ArtifactsPlace "artifactsPlace",
        /// By task, then by artifact.
        artifacts_notes: ById<ById<Shared<ArtifactNotesDraft>>> = ArtifactsNotes "artifactsNotes",
        browser_open_tasks: Ids = BrowserOpenTasks "browserOpenTasks",
        /// Closed panes whose page stays alive.
        browser_held_tasks: Ids = BrowserHeldTasks "browserHeldTasks",
        browser_guest_tasks: ById<i64> = BrowserGuestTasks "browserGuestTasks",
        browser_crashed_tasks: ById<BrowserCrashKind> = BrowserCrashedTasks "browserCrashedTasks",
        browser_offscreen_tasks: Ids = BrowserOffscreenTasks "browserOffscreenTasks",
        browser_offscreen_driven_tasks: Ids = BrowserOffscreenDrivenTasks "browserOffscreenDrivenTasks",
        browser_url_refresh_tokens: ById<u64> = BrowserUrlRefreshTokens "browserUrlRefreshTokens",
        browser_navigate_requests: ById<Shared<BrowserNavigateRequest>> = BrowserNavigateRequests "browserNavigateRequests",
        changes_selected_commit: ById<Option<String>> = ChangesSelectedCommit "changesSelectedCommit",
        changes_history_height: ById<Number> = ChangesHistoryHeight "changesHistoryHeight",
        completed_view_request: Option<Shared<CompletedViewRequest>> = CompletedViewRequest "completedViewRequest",
        maximized_tasks: Ids = MaximizedTasks "maximizedTasks",
        /// The tasks whose saved panels were read into this state.
        hydrated_detail_view_tasks: Ids = HydratedDetailViewTasks "hydratedDetailViewTasks",

        // The Command Terminal. The key of a map is `transient_key` of a project and a slot.
        command_bar_visible: bool = CommandBarVisible "commandBarVisible",
        command_bar_opening: bool = CommandBarOpening "commandBarOpening",
        /// Goes up each time the panel should hide.
        command_bar_hide_nonce: u64 = CommandBarHideNonce "commandBarHideNonce",
        transient_sessions: ById<Shared<TransientSessionEntry>> = TransientSessions "transientSessions",
        pending_command_terminal_resumes: ById<Shared<CommandTerminalResume>> = PendingCommandTerminalResumes "pendingCommandTerminalResumes",
        command_terminal_prompt_launches: Rows<CommandTerminalPromptLaunch> = CommandTerminalPromptLaunches "commandTerminalPromptLaunches",
        pending_command_terminal_prompts: ById<String> = PendingCommandTerminalPrompts "pendingCommandTerminalPrompts",
        pending_command_terminal_window_actions: ById<Shared<RequestedWindowAction>> = PendingCommandTerminalWindowActions "pendingCommandTerminalWindowActions",
        command_terminal_reveal: Option<Shared<CommandTerminalReveal>> = CommandTerminalReveal "commandTerminalReveal",

        // The Shell pane. The key is `shell_pane_entity_id`.
        shell_open_entities: Ids = ShellOpenEntities "shellOpenEntities",
        shell_view_mode: ById<PaneViewMode> = ShellViewMode "shellViewMode",
        /// How many panes show each shell session.
        mounted_shell_panes: Shared<IndexMap<String, u32>> = MountedShellPanes "mountedShellPanes",
    }
}
