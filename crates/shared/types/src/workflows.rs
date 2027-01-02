//! Workflows: linked tasks that run on their own.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{
    Number, OrUnknown, PermissionMode, PlanApproval, Session, SuspendedBy, Task, TaskRunMode,
};

string_enum! {
    /// A workflow's lifecycle.
    pub enum WorkflowState {
        Draft = "draft",
        Running = "running",
        Paused = "paused",
        Done = "done",
    }
}

/// How a planned task will run, in the task row's own shape, so Start copies them onto the task it
/// creates: the base branch (null is the board's), the Worktree or Project choice (null is the
/// project's setting), and Column Settings with a profile or an agent override.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowTaskRunSettings {
    /// The base branch a user explicitly chose for this task.
    #[serde(deserialize_with = "required")]
    pub base_branch: Option<String>,
    #[serde(deserialize_with = "required")]
    pub use_worktree: Option<Number>,
    /// Which of the two run modes the user chose (see `TaskRunMode`).
    pub run_mode: OrUnknown<TaskRunMode>,
    /// The Board Profile (`kangentic.json` `profiles`) whose per-column strategy deltas this task
    /// follows as it moves across the board.
    #[serde(deserialize_with = "required")]
    pub profile_id: Option<String>,
    /// Per-task agent override set at task creation.
    #[serde(deserialize_with = "required")]
    pub agent_override: Option<String>,
    /// Per-task model override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(deserialize_with = "required")]
    pub model_override: Option<String>,
    /// Per-task effort override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(deserialize_with = "required")]
    pub effort_override: Option<String>,
    /// Per-task permission mode override.
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
}

/// One planned task in a workflow that has not started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDraftTask {
    pub key: String,
    pub title: String,
    pub description: String,
    /// The project the task is created in; null is the workflow's home project.
    #[serde(deserialize_with = "required")]
    pub project_id: Option<String>,
    /// The board of that project the task is created on. Without one it is the home board, as in every plan
    /// saved before a project could have several.
    #[serde(default)]
    pub board_id: Option<String>,
    /// A task already on the board that the workflow takes in at Start, instead of creating one.
    #[serde(deserialize_with = "required")]
    pub existing_task_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub route_start_swimlane_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub route_last_swimlane_id: Option<String>,
    pub skipped_swimlane_ids: Vec<String>,
    /// Its Asked Waits, as `Task.wait_swimlane_ids`.
    pub wait_swimlane_ids: Vec<String>,
    pub labels: Vec<String>,
    pub priority: Number,
    #[serde(deserialize_with = "required")]
    pub canvas_x: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub canvas_y: Option<Number>,
    /// Its own plan approval, or null to follow its plan columns.
    #[serde(deserialize_with = "required")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
    /// The base branch a user explicitly chose for this task.
    #[serde(deserialize_with = "required")]
    pub base_branch: Option<String>,
    #[serde(deserialize_with = "required")]
    pub use_worktree: Option<Number>,
    /// Which of the two run modes the user chose (see `TaskRunMode`).
    pub run_mode: OrUnknown<TaskRunMode>,
    /// The Board Profile (`kangentic.json` `profiles`) whose per-column strategy deltas this task
    /// follows as it moves across the board.
    #[serde(deserialize_with = "required")]
    pub profile_id: Option<String>,
    /// Per-task agent override set at task creation.
    #[serde(deserialize_with = "required")]
    pub agent_override: Option<String>,
    /// Per-task model override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(deserialize_with = "required")]
    pub model_override: Option<String>,
    /// Per-task effort override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(deserialize_with = "required")]
    pub effort_override: Option<String>,
    /// Per-task permission mode override.
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
}

/// "blocked waits for blocker", by draft keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDraftLink {
    pub blocker: String,
    pub blocked: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDraft {
    pub tasks: Vec<WorkflowDraftTask>,
    pub links: Vec<WorkflowDraftLink>,
}

/// A set of linked tasks with its own agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String,
    pub title: String,
    /// The text it was made from (a source task's title and description), never rewritten.
    #[serde(deserialize_with = "required")]
    pub brief: Option<String>,
    /// The To Do task it was made from, which moves to Done at Start.
    #[serde(deserialize_with = "required")]
    pub source_task_id: Option<String>,
    pub state: OrUnknown<WorkflowState>,
    /// The planned tasks until Start; null once started.
    #[serde(deserialize_with = "required")]
    pub draft: Option<WorkflowDraft>,
    /// Which `--kng-chart-N` slot (1 to 6) colors its icon.
    pub color_slot: Number,
    /// Bumped on every save and edit, so a save over a changed workflow is refused.
    pub revision: Number,
    pub created_at: String,
    #[serde(deserialize_with = "required")]
    pub started_at: Option<String>,
    #[serde(deserialize_with = "required")]
    pub finished_at: Option<String>,
    /// When it was last paused, while it is paused (the picker's "Paused yesterday 18:20"); null
    /// otherwise.
    #[serde(deserialize_with = "required")]
    pub paused_at: Option<String>,
    /// The done tasks a person reopened, which paused it (#1334), each with when.
    #[serde(deserialize_with = "required")]
    pub reopened_tasks: Option<Vec<WorkflowReopenedTask>>,
    /// The agent that last ran as the workflow's agent; null until it first starts.
    #[serde(deserialize_with = "required")]
    pub agent_name: Option<String>,
    /// The id that conversation resumes by (`--resume`).
    #[serde(deserialize_with = "required")]
    pub agent_session_id: Option<String>,
    /// The checkout that conversation ran in, where the agent CLI keeps its history; null until it
    /// first starts.
    #[serde(deserialize_with = "required")]
    pub agent_cwd: Option<String>,
    /// Where that conversation's CLI ran when it was not this machine, as JSON (`StoredCliTarget`):
    /// a WSL distro, whose home holds the history.
    #[serde(deserialize_with = "required")]
    pub agent_cli_target: Option<String>,
    /// Registered projects the workflow agent asked to read (`kangentic_request_project_access`),
    /// beyond its home project and the projects its tasks are on, which it always reads.
    pub agent_read_project_ids: Vec<String>,
    /// Legacy: the whole-workflow plan approval older versions let the user pick.
    #[serde(deserialize_with = "required")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
}

/// A done task a person moved out of Done, which paused its workflow, and when (UTC ISO).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowReopenedTask {
    pub task_id: String,
    pub reopened_at: String,
}

string_enum! {
    pub enum WorkflowReopenNoticeEventKind {
        Paused = "paused",
        Resumed = "resumed",
    }
}

/// Pushed when a reopen pauses a workflow, or its reopened tasks being back in Done resume it
/// (#1334), for the "Workflow paused" and "Workflow resumed" toasts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowReopenNoticeEvent {
    /// The workflow's home project.
    pub project_id: String,
    pub workflow_id: String,
    pub kind: WorkflowReopenNoticeEventKind,
    /// The reopened tasks the notice names ("Task #15").
    pub task_display_ids: Vec<Number>,
}

/// A workflow task whose agent its workflow's Pause or Resume could not stop or bring back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowAgentFailure {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
}

/// A board task a plan took in that was already in Done (or archived) when the workflow started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowFinishedTakeIn {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
}

/// What a workflow's Start did beyond starting it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStartReport {
    /// Taken-in tasks that were already done, which joined as finished.
    pub counted_finished: Vec<WorkflowFinishedTakeIn>,
}

/// What a workflow's Pause did to its tasks' agents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowPauseReport {
    /// Agents that were live and are now paused.
    pub paused: Number,
    /// Tasks that had no live agent, so there was nothing to pause.
    pub not_live: Number,
    /// Tasks whose pause threw: their agents may still be running.
    pub failed: Vec<WorkflowAgentFailure>,
}

/// What a workflow's Resume did to its tasks' agents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowResumeReport {
    /// Paused agents brought back on their conversations.
    pub resumed: Number,
    /// Starts accepted for tasks in an agent column that had none.
    pub started: Number,
    /// Tasks whose agent was already live, left alone.
    pub already_running: Number,
    /// Tasks whose resume or start failed.
    pub failed: Vec<WorkflowAgentFailure>,
}

/// What a workflow's delete may also do: take its tasks that never started with it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDeleteOptions {
    /// Delete its tasks still in To Do that never had a session or a worktree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_never_started: Option<bool>,
}

/// A task its workflow's delete could not delete.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDeleteFailure {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
    /// The delete's error message.
    pub reason: String,
}

/// What a workflow's delete did to its tasks that never started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDeleteReport {
    pub deleted: Number,
    pub failed: Vec<WorkflowDeleteFailure>,
}

string_enum! {
    pub enum WorkflowRouteStepState {
        Done = "done",
        Current = "current",
        Ahead = "ahead",
        Skipped = "skipped",
    }
}

/// One column between To Do and Done on a workflow task's board, as the Workflows view's route rail
/// draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRouteStep {
    pub swimlane_id: String,
    pub name: String,
    #[serde(deserialize_with = "required")]
    pub color: Option<String>,
    #[serde(deserialize_with = "required")]
    pub icon: Option<String>,
    /// `done`: the task left it; `current`: the task is in it; `ahead`: on the route, not reached;
    /// `skipped`: off the route.
    pub state: WorkflowRouteStepState,
    /// When the task last left this column, for a `done` step.
    #[serde(deserialize_with = "required")]
    pub finished_at: Option<String>,
    /// Whether the card waits for the user here once the column's agent is done: `board` when the
    /// column's own rows make it a person's gate (always on, locked), `asked` for the task's own
    /// Wait, null for neither.
    #[serde(deserialize_with = "required")]
    pub wait: WorkflowStepWait,
    /// Set when the column runs the task in plan mode once its Board Profile is folded in, on the
    /// route or skipped (#1352): its Wait is then the task's plan approval, and `wait` is never
    /// `asked`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan: Option<Option<WorkflowStepPlan>>,
}

string_enum! {
    /// See `WorkflowRouteStep.wait`.
    pub enum WorkflowStepWaitValue {
        Asked = "asked",
        Board = "board",
    }
}

/// See `WorkflowRouteStep.wait`.
pub type WorkflowStepWait = Option<WorkflowStepWaitValue>;

/// A plan-mode step of a workflow task's route; see `WorkflowRouteStep.plan`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStepPlan {
    /// The agent that would run the task there declares `supportsPlanAutoApproval`.
    pub can_approve: bool,
    /// That agent's display name, for the reason its plans always wait.
    pub agent_name: String,
}

/// A board's To Do or Done column: an end of every task's journey on that board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowColumnEnd {
    pub swimlane_id: String,
    pub name: String,
    #[serde(deserialize_with = "required")]
    pub color: Option<String>,
    #[serde(deserialize_with = "required")]
    pub icon: Option<String>,
}

/// A board's two journey ends, which a card's step track draws before and after the route (To Do
/// first, Done last); null where the board has no such column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowBoardEnds {
    #[serde(deserialize_with = "required")]
    pub todo: Option<WorkflowColumnEnd>,
    #[serde(deserialize_with = "required")]
    pub done: Option<WorkflowColumnEnd>,
}

string_enum! {
    /// Where a workflow task is: `planned` exists only in a workflow that has not started.
    pub enum WorkflowTaskPlace {
        Planned = "planned",
        Todo = "todo",
        Working = "working",
        Done = "done",
    }
}

string_enum! {
    pub enum WorkflowJoinCandidatePlace {
        Todo = "todo",
        Working = "working",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowJoinCandidateColumn {
    pub name: String,
    #[serde(deserialize_with = "required")]
    pub color: Option<String>,
    #[serde(deserialize_with = "required")]
    pub icon: Option<String>,
}

/// A board task outside the workflow that Add blocker offers: picking it makes the task wait for
/// it, and it joins the workflow where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowJoinCandidate {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
    pub title: String,
    pub place: WorkflowJoinCandidatePlace,
    /// The column it is in.
    pub column: WorkflowJoinCandidateColumn,
    /// The name of the board it is on. None in a project with one board.
    #[serde(default)]
    pub board_name: Option<String>,
}

/// One task of a workflow as the Workflows view reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowViewTask {
    pub key: String,
    pub project_id: String,
    /// The board it is on, or will be on once created. None when the columns of its project cannot be read.
    #[serde(default)]
    pub board_id: Option<String>,
    /// The board task, once created.
    #[serde(deserialize_with = "required")]
    pub task: Option<Task>,
    /// The planned task, while the workflow has not started.
    #[serde(deserialize_with = "required")]
    pub planned: Option<WorkflowDraftTask>,
    pub title: String,
    #[serde(deserialize_with = "required")]
    pub display_id: Option<Number>,
    pub place: WorkflowTaskPlace,
    /// The column it is in, once created.
    #[serde(deserialize_with = "required")]
    pub swimlane_id: Option<String>,
    pub steps: Vec<WorkflowRouteStep>,
    /// Where a hand placed its card on the canvas; null is the automatic layout.
    #[serde(deserialize_with = "required")]
    pub canvas_x: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub canvas_y: Option<Number>,
    /// Tasks it waits for that the read could not name: their links hold, but their project's
    /// database would not open.
    pub unnamed_blocker_count: Number,
    /// Why its running workflow stalled on it (its recovery ran out, a pause stopped it, or it
    /// cannot start), while that holds; null otherwise.
    #[serde(deserialize_with = "required")]
    pub stall_reason: Option<String>,
    /// Its plan approval and where it comes from; null when no column on its route runs in plan
    /// mode.
    #[serde(deserialize_with = "required")]
    pub plan_approval: Option<TaskPlanApproval>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlanApprovalColumn {
    pub name: String,
    pub board_name: String,
}

/// A workflow task's plan approval as main resolves it (`taskPlanApproval`,
/// `src/shared/workflows/plan-approval.ts`): what the task carries, what its plan columns give, and
/// what happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlanApproval {
    /// What the task carries (`Task.plan_approval`); null follows its plan columns.
    #[serde(deserialize_with = "required")]
    pub set: Option<OrUnknown<PlanApproval>>,
    /// What happens.
    pub value: OrUnknown<PlanApproval>,
    /// What its plan columns give with nothing set: Automatic only when every one is, and runs an
    /// agent that can approve plans.
    pub column_value: OrUnknown<PlanApproval>,
    /// Some plan column on its route runs an agent whose plans Kangentic can approve.
    pub can_approve: bool,
    /// The plan column that decided `columnValue`, and its board's name.
    pub column: TaskPlanApprovalColumn,
    /// The agent that cannot approve plans, when `canApprove` is false.
    #[serde(deserialize_with = "required")]
    pub agent_name: Option<String>,
    /// When `canApprove` is true: the agent of a plan column on its route that Kangentic cannot
    /// approve plans for, whose plans wait even with Automatic; null when every plan column's agent
    /// can.
    #[serde(deserialize_with = "required")]
    pub waiting_agent_name: Option<String>,
    /// In Done, or past its last plan column: nothing it sets changes anything now.
    pub passed: bool,
}

/// "blocked waits for blocker", by `WorkflowViewTask.key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowViewLink {
    pub blocker_key: String,
    pub blocked_key: String,
}

/// A started task a plan makes wait for another, which Start resets to To Do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStartedWaiter {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
}

/// What the Workflows view draws for one workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDetail {
    pub workflow: Workflow,
    pub home_project_id: String,
    pub tasks: Vec<WorkflowViewTask>,
    pub links: Vec<WorkflowViewLink>,
    /// Each project a task is on, by id; more than one is a workflow across boards.
    pub project_names: IndexMap<String, String>,
    /// The name of each board a task is on, by board id. Only boards of a project that has several.
    #[serde(default)]
    pub board_names: IndexMap<String, String>,
    /// The home board of the home project, where a planned task that names no board goes. None when its columns
    /// cannot be read.
    #[serde(default)]
    pub home_board_id: Option<String>,
    /// The To Do and Done columns of each board a task is on, by board id: the two ends a card's step
    /// track draws, and the Done color a Done card wears (its own board's, not the open board's).
    pub board_ends: IndexMap<String, WorkflowBoardEnds>,
    /// The started tasks Start would reset to To Do.
    pub started_waiters: Vec<WorkflowStartedWaiter>,
}

/// What the Workflows view's agent pane shows: the workflow's own agent, or why it has none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowAgentStatus {
    /// Its session, running, queued or paused; null when it has none.
    #[serde(deserialize_with = "required")]
    pub session: Option<Session>,
    /// Why the workflow agent cannot run, written for the user; null when it can.
    #[serde(deserialize_with = "required")]
    pub unavailable: Option<String>,
    /// True when nothing started because the Workflow agent setting is not complete
    /// (`workflowAgentSetupGap`): the pane asks for it instead.
    pub setup_needed: bool,
    /// True when an open started nothing because the workflow has a plan and no workflow agent has
    /// ever run (another session created it over MCP): the pane offers Ask for changes, which
    /// starts the agent on the saved plan.
    pub starts_on_request: bool,
}

/// One row of the Workflows picker, with the counts the header shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSummary {
    pub workflow: Workflow,
    pub task_count: Number,
    pub done_count: Number,
    /// Started and not done.
    pub in_progress_count: Number,
    /// In To Do with nothing left to wait for: starts when an agent slot is free.
    pub queued_count: Number,
    /// In To Do, waiting for a task that is not done.
    pub blocked_count: Number,
    /// In To Do and never started: no session ever, no worktree, never in another column.
    pub never_started_count: Number,
    /// Each created task as a board card shows it, by task id: what its footer says it waits for,
    /// and where a person may drag it.
    pub board_tasks: IndexMap<String, WorkflowBoardTask>,
    /// The workflow's own agent as its picker row names it; null when it has no session.
    #[serde(deserialize_with = "required")]
    pub agent: Option<WorkflowAgentSummary>,
    /// The tasks a running workflow is stalled on, and why, for the rail's amber mark.
    pub stalled_tasks: Vec<WorkflowStalledTask>,
    /// Projects holding its tasks that are hidden because their SSH host was removed: why it is
    /// paused and cannot resume.
    pub hidden_boards: Vec<String>,
    /// The started tasks past To Do whose agent a person or the idle timeout paused, and that have
    /// no live agent.
    pub paused_tasks: Vec<WorkflowPausedTask>,
}

string_enum! {
    pub enum WorkflowPausedTaskSuspendedBy {
        User = "user",
        Auto = "auto",
    }
}

/// A workflow task whose agent is paused, and who paused it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowPausedTask {
    pub task_id: String,
    pub display_id: Number,
    /// The column the task sits in.
    pub column_name: String,
    /// `user` for a Pause, `auto` for the idle timeout.
    pub suspended_by: WorkflowPausedTaskSuspendedBy,
    /// When its agent was paused (UTC ISO), from its session record, or null when the record is not
    /// found.
    #[serde(deserialize_with = "required")]
    pub paused_at: Option<String>,
}

/// A board card whose agent is paused, as its project's row in the project sidebar lists it: the
/// card's latest session is suspended, by anyone, and its start did reach an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPausedTask {
    pub task_id: String,
    pub display_id: Number,
    pub title: String,
    /// The column the card sits in.
    pub column_name: String,
    /// The board that column is on. None for a card whose column is gone.
    #[serde(default)]
    pub board_id: Option<String>,
    /// `auto` reads "Paused while idle"; any other cause reads "Paused".
    #[serde(deserialize_with = "required")]
    pub suspended_by: Option<OrUnknown<SuspendedBy>>,
}

/// Every project's paused cards, keyed by project id, in board order.
pub type PausedTasksByProject = IndexMap<String, Vec<ProjectPausedTask>>;

/// One row of the Workflows page's list: a workflow of any project, finished ones included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowListEntry {
    /// The project whose database holds the workflow.
    pub home_project_id: String,
    /// The projects its tasks live in, home first.
    pub project_ids: Vec<String>,
    pub summary: WorkflowSummary,
}

/// A task a running workflow is stalled on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStalledTask {
    pub task_id: String,
    pub display_id: Number,
    pub reason: String,
}

string_enum! {
    pub enum WorkflowAgentSummaryState {
        Active = "active",
        Idle = "idle",
        Paused = "paused",
    }
}

/// A workflow's own agent, for the picker's note ("Agent idle, last message 10:44").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowAgentSummary {
    /// `active` mid-turn, `idle` waiting for the user, `paused` suspended.
    pub state: WorkflowAgentSummaryState,
    /// When its last turn ended in this run of the app (ISO); null when none was seen.
    #[serde(deserialize_with = "required")]
    pub last_reply_at: Option<String>,
    /// The agent's session, when it is a new conversation started because the earlier one could not
    /// be resumed; null otherwise.
    #[serde(deserialize_with = "required")]
    pub started_over_session_id: Option<String>,
}

/// A started workflow's task as its board card shows it: the footer and the lock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowBoardTask {
    /// The task's #N ticket number, for the Workflows list's Activity tip ("#31 Asking you a
    /// question").
    pub display_id: Number,
    /// The tasks it waits for that are not done, as the footer names them: "#413", or "a task" for
    /// one whose project's database would not open.
    pub waiting_for: Vec<String>,
    /// It has a link, either way: the strip's links button and hover show them only then.
    pub has_links: bool,
    /// Why its running workflow stalled on it, while that holds; null otherwise.
    #[serde(deserialize_with = "required")]
    pub stall_reason: Option<String>,
}

/// A task the Workflows view adds (Add task) or edits before Start (the Edit Task window).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowTaskInput {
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
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    /// The project it goes to; omitted is the workflow's home project.
    #[serde(
        rename = "projectId",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// The board of that project; omitted is its home board. Another one for a planned task starts its route over.
    #[serde(
        rename = "boardId",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub board_id: Option<Option<String>>,
}

/// A card's place on the canvas, by `WorkflowViewTask.key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowCanvasPosition {
    pub key: String,
    pub x: Number,
    pub y: Number,
}

/// A task a workflow replaced at Start: the To Do task it was made from, which Start moved to Done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSupersession {
    pub source_task_id: String,
    pub workflow_id: String,
    pub title: String,
    pub color_slot: Number,
}

/// Pushed when a workflow or its tasks change, so every window that shows it reloads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowChangedEvent {
    /// The workflow's home project.
    pub project_id: String,
    pub workflow_id: String,
}

/// Pushed when every task in a workflow reaches Done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowCompletedEvent {
    pub workflow_id: String,
    pub title: String,
    pub task_count: Number,
    /// The workflow's home project.
    pub project_id: String,
}

/// Pushed when a running workflow stalls on one of its tasks, for the Workflow Stalled toast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStalledEvent {
    pub workflow_id: String,
    /// The task's own project, which may not be the workflow's home.
    pub project_id: String,
    pub task_id: String,
    pub task_title: String,
    /// Why it stalled, as the notice and the task's mark say it.
    pub reason: String,
}
