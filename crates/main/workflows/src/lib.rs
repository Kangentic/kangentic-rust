//! Linked tasks that run on their own: `src/main/workflows/` of the original.
//!
//! **One thread.** The original runs on one thread and relies on it: nothing comes between two lines unless
//! there is an `await` between them. So nothing here is `Send`. One thread owns it all, with one
//! [`Timers`](kangentic_activity_tracking::Timers), and a caller on another thread sends it a message.
//!
//! **What another part of the app does** is a trait in [`app`], [`agent::agent_app`], [`turn::turn_app`],
//! [`service::service_app`] or [`engine::engine_app`], one for each part, so that they can be connected one at a time. What has
//! landed of it is connected already.
//!
//! **A project's database** is a lock that other threads wait for, so nothing holds a
//! [`Database`](app::Database) across an `.await`.
//!
//! **No borrow of a `RefCell` lives across an `.await`, a call to a trait of [`app`] or a call to a
//! listener.** Each of those can come back into this crate.

pub mod agent;
pub mod app;
mod automation_agent_reply;
pub mod engine;
mod error;
mod landed;
mod recovery;
pub mod service;
mod session_refresh;
mod tasks;
pub mod turn;
mod workflows;

#[cfg(test)]
mod tests;

pub use agent::agent_effort::AgentEfforts;
pub use agent::agent_prompt::{WORKFLOW_AGENT_VARIABLE_NAMES, WorkflowAgentContinueReason};
pub use agent::agent_record::{AgentRecordInput, workflow_agent_session_record};
pub use agent::{AgentGrid, ProjectAccess, ProjectAccessWhen, ReadableProject, RestartOutcome};
pub use engine::memory_gate::{
    GateDecision, GateHold, GateMemoryReading, PACE_MS, TURN_WAIT_MS, WorkflowMemoryGate,
};
pub use engine::{EngineStats, StartBackoff, WorkflowEngine};
pub use error::WorkflowError;
pub use recovery::catch_up::{CatchUp, ResumedSession};
pub use recovery::hang_check::INTERRUPT_LANDING_MS;
pub use recovery::nudge::{LandedSibling, NudgeInput, OpenShellFact, nudge_message};
pub use recovery::recovery_state::{
    ForgetListener, HeldMove, HeldMoveKind, PendingNudge, RecoveryEntry, RecoveryStates,
    RecoveryVerdict, SharedRecovery, WORKING_WAIT_MS, WorkflowStepVerdict,
};
pub use recovery::{
    AttemptRunner, HOLD_RECHECK_MS, OUTAGE_RETRY_MS, PRESENCE_WINDOW_MS, RECOVERY_DELAYS_MS,
    RecoveryTarget, RowMove, StepPlace,
};
pub use service::board_remap::{remap_route_to_board, restore_route_after_rollback};
pub use service::changed::{ChangedListener, ChangedWindow, ListenerId};
pub use service::format::{
    describe_plan_approval_for_reply, describe_routes_for_reply, describe_state,
    describe_waits_for_reply, format_workflow, list_of, project_task_label,
};
pub use service::lock_check::WorkflowMove;
pub use service::project_probe::ProjectProbe;
pub use service::reopen::ReopenRecord;
pub use service::view::{DefaultRouteGate, WorkflowTaskView, WorkflowView};
pub use service::{
    AddedTaskInput, DeletedWorkflow, FailedDeletion, LinkEndSelector, LinkedTasks,
    LinkedTasksInput, MAX_WORKFLOW_TASKS, NeverStartedDeletion, PauseOptions, PausedWorkflow,
    PlanInput, PlanLinkInput, PlannedTaskInput, ReleasedWorkflowTask, RemovalDependent,
    ResumedWorkflow, RunSettingsChange, SentBackTask, StartResult, TaskRoute, TaskRouteInput,
    TaskToSendBack, ViewTaskInput, WorkflowRemoval, merge_run_settings, run_settings_create_input,
    workflow_title_key,
};
pub use session_refresh::SessionRefresh;
pub use tasks::{HiddenWorkflowTask, WorkflowTask, WorkflowTasksRead, hidden_boards_of};
pub use turn::needs_owner::{WORKFLOW_NEEDS_OWNER_LINE, needs_owner_question};
pub use turn::no_changes::{WORKFLOW_NO_CHANGES_LINE, no_changes_reason};
pub use turn::step::{
    HELD_MOVE_RELEASED_REASON, ReleasedMove, RowConditionAnswer, StepInput, StepOutcome,
    WORKFLOW_STEP_CHECK_ID, WorkflowStepResult,
};
pub use turn::step_condition::{
    StepExitConditionHold, StepExitRow, StepExitVerdict, StepRoute, WorkflowBlocker,
    column_exit_rows, describe_step_route, forward_move_row_names, is_send_back_only,
    step_exit_verdict, workflow_blocker_conditions, workflow_step_condition,
};
pub use turn::task_plan_approval::TaskOnBoard;
pub use turn::wait::PERSON_GATE_LINE;
pub use workflows::{Wake, Workflows};
