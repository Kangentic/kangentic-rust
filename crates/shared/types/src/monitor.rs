//! The Agent Monitor, and the task details it and the other windows open.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{
    ActivityReason, ActivityState, AgentProjectExecution, BoardName, EventType, Number, OrUnknown,
    PRMergeReadiness, PRState, SessionStatus, StartBlockedReason, SuspendedBy, Swimlane, Task,
    WorkflowBoardEnds, WorkflowRouteStep, WorkflowTaskPlace,
};

string_enum! {
    /// The attention bucket a row falls into.
    pub enum MonitorStateBucket {
        NeedsYou = "needs-you",
        Working = "working",
        Idle = "idle",
        Finished = "finished",
    }
}

string_enum! {
    /// How the monitor arranges its rows.
    pub enum MonitorLayout {
        Cards = "cards",
        Table = "table",
        List = "list",
    }
}

string_enum! {
    /// How rows are sectioned.
    pub enum MonitorGroupBy {
        State = "state",
        Project = "project",
    }
}

string_enum! {
    /// Row order WITHIN a section.
    pub enum MonitorSort {
        LongestRunning = "longest-running",
        RecentlyStarted = "recently-started",
    }
}

/// The subset of `SessionEvent` a monitor row carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorLastEvent {
    pub r#type: OrUnknown<EventType>,
    /// The rendered "doing now" line.
    #[serde(deserialize_with = "required")]
    pub detail: Option<String>,
}

/// A monitor row's workflow: what the strip and the Workflow column draw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorRowWorkflow {
    pub id: String,
    pub title: String,
    pub color_slot: Number,
}

/// A monitor row's step track, the inputs `WorkflowStepTrack` draws from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorRowTrack {
    pub steps: Vec<WorkflowRouteStep>,
    #[serde(deserialize_with = "required")]
    pub ends: Option<WorkflowBoardEnds>,
    pub place: WorkflowTaskPlace,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSessionRow {
    pub session_id: String,
    pub project_id: String,
    pub project_name: String,
    pub task_id: String,
    pub task_title: String,
    /// The last few meaningful rendered lines of this session's terminal.
    pub output_peek: Vec<String>,
    /// The task's description, so the card can honor a Card Preview of `description` the way the
    /// board card does.
    #[serde(deserialize_with = "required")]
    pub description: Option<String>,
    /// The task's #N ticket number; null when the task row could not be resolved.
    #[serde(deserialize_with = "required")]
    pub display_id: Option<Number>,
    /// Swimlane (column) name the task currently sits in.
    pub column_name: String,
    /// Branch a Command Terminal is working on.
    #[serde(deserialize_with = "required")]
    pub command_terminal_branch: Option<String>,
    /// The task's column automations are paused, as `canTaskRunAutomations` answers, so the card
    /// and the row wear the board's "Automations paused" mark.
    pub automations_disabled: bool,
    /// The task's workflow, for the strip and the table's Workflow column.
    #[serde(deserialize_with = "required")]
    pub workflow: Option<MonitorRowWorkflow>,
    /// The step track a card draws: a workflow task's route, or for any other task its board's
    /// columns in order (`routeSteps` over the board).
    #[serde(deserialize_with = "required")]
    pub track: Option<MonitorRowTrack>,
    /// The agent has reported its model.
    pub model_reported: bool,
    /// Its shell is slow to run the agent's command (`Session.startSlow`), so the card says it is
    /// starting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_slow: Option<bool>,
    /// Why this row's start never reached an agent, for the card's footer.
    #[serde(deserialize_with = "required")]
    pub start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
    /// Who paused this row (`Session.suspendedBy`), for the card's footer.
    #[serde(deserialize_with = "required")]
    pub suspended_by: Option<OrUnknown<SuspendedBy>>,
    /// A browser is running for this task in any state (showing, hidden, parked, popped out, or
    /// offscreen), for the card's globe.
    pub browser_running: bool,
    /// Index into the project's priority scale; 0 (the bottom entry) draws no pill.
    pub priority: Number,
    pub labels: Vec<String>,
    #[serde(deserialize_with = "required")]
    pub pr_url: Option<String>,
    #[serde(deserialize_with = "required")]
    pub pr_number: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub pr_state: Option<OrUnknown<PRState>>,
    #[serde(deserialize_with = "required")]
    pub pr_merge_readiness: Option<OrUnknown<PRMergeReadiness>>,
    /// Adapter name captured at spawn (e.g. "claude").
    #[serde(deserialize_with = "required")]
    pub agent_name: Option<String>,
    /// The agent-reported live model when available, else the model the session was
    /// spawned/resumed/switched with.
    #[serde(deserialize_with = "required")]
    pub model_display_name: Option<String>,
    /// Reasoning effort the session was actually spawned/resumed/switched with (`applied_effort`).
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    /// Permission mode the session was spawned under.
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<String>,
    pub started_at: String,
    /// UTC ISO exit time from the owning project's `sessions` row; null while live.
    #[serde(deserialize_with = "required")]
    pub exited_at: Option<String>,
    pub status: SessionStatus,
    #[serde(deserialize_with = "required")]
    pub activity: Option<ActivityState>,
    #[serde(deserialize_with = "required")]
    pub activity_reason: Option<ActivityReason>,
    /// Last telemetry event, rendered as the row's "doing now" line.
    #[serde(deserialize_with = "required")]
    pub last_event: Option<MonitorLastEvent>,
    /// Context-window usage 0-100, or null when the window size is unknown.
    #[serde(deserialize_with = "required")]
    pub context_percent: Option<Number>,
    pub isolated: bool,
    /// A Command Terminal (transient) session rather than a task agent.
    pub is_command_terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSnapshot {
    pub rows: Vec<MonitorSessionRow>,
    /// UTC ISO stamp of when main assembled this snapshot.
    pub generated_at: String,
}

string_enum! {
    /// Which surface hosts a task detail.
    pub enum TaskDetailHost {
        Board = "board",
        Monitor = "monitor",
        Workflows = "workflows",
        TaskPopOut = "task-pop-out",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetailOwner {
    pub web_contents_id: Number,
    pub host: TaskDetailHost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TaskDetailDestination {
    FocusedExisting {
        owner: TaskDetailOwner,
    },
    OpenHere {
        owner: TaskDetailOwner,
        #[serde(deserialize_with = "required")]
        closed_elsewhere: Option<TaskDetailOwner>,
    },
}

/// A task detail open in a DIFFERENT renderer than the one receiving it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetailRemoteOwner {
    pub project_id: String,
    pub task_id: String,
}

string_enum! {
    pub enum TaskDetailBundleShortcutSource {
        Team = "team",
        Local = "local",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskDetailBundleShortcut {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub command: String,
    pub source: TaskDetailBundleShortcutSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetailBundleConfig {
    pub label_colors: IndexMap<String, String>,
    pub default_base_branch: String,
    pub worktrees_enabled: bool,
    /// Per-agent execution mode, so the branch hint can say a remote agent gets no local worktree.
    pub agent_execution: IndexMap<String, AgentProjectExecution>,
    pub browser_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetailBundle {
    pub task: Task,
    pub project_id: String,
    pub project_name: String,
    pub project_path: String,
    #[serde(deserialize_with = "required")]
    pub default_agent: Option<String>,
    /// Of every board of the project.
    pub swimlanes: Vec<Swimlane>,
    /// The boards these columns are on, in their order.
    #[serde(default)]
    pub boards: Vec<BoardName>,
    pub shortcuts: Vec<TaskDetailBundleShortcut>,
    pub config: TaskDetailBundleConfig,
}

/// The user's persisted monitor view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorView {
    pub layout: OrUnknown<MonitorLayout>,
    pub group_by: OrUnknown<MonitorGroupBy>,
    pub sort: OrUnknown<MonitorSort>,
    /// Show only sessions with a live agent - the Idle and Active buckets - hiding Paused and
    /// Recently finished.
    pub live_only: bool,
    /// Empty = every project.
    pub project_filter: Vec<String>,
    /// Empty = every state.
    pub state_filter: Vec<OrUnknown<MonitorStateBucket>>,
    pub text_filter: String,
}
