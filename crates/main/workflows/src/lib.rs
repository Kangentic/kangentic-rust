//! Linked tasks that run on their own: `src/main/workflows/` of the original.
//!
//! **One thread.** The original runs on one thread and relies on it: nothing comes between two lines unless
//! there is an `await` between them. So nothing here is `Send`. One thread owns it all, with one
//! [`Timers`](kangentic_activity_tracking::Timers), and a caller on another thread sends it a message.
//!
//! **What another part of the app does** is a trait in [`app`], [`agent_app`], [`turn_app`],
//! [`service_app`] or [`engine_app`], one for each part, so that they can be connected one at a time. What has
//! landed of it is connected already.
//!
//! **A project's database** is a lock that other threads wait for, so nothing holds a
//! [`Database`](app::Database) across an `.await`.
//!
//! **No borrow of a `RefCell` lives across an `.await`, a call to a trait of [`app`] or a call to a
//! listener.** Each of those can come back into this crate.

mod agent;
pub mod agent_app;
mod agent_effort;
mod agent_prompt;
mod agent_record;
mod announce;
pub mod app;
mod catch_up;
mod changed;
mod engine;
pub mod engine_app;
mod error;
mod format;
mod hang_check;
mod home;
mod landed;
mod lock_check;
mod memory_gate;
mod needs_owner;
mod no_changes;
mod nudge;
mod paused_tasks;
mod project_probe;
mod project_removal;
mod prompt_facts;
mod recovery;
mod recovery_state;
mod reopen;
mod requests;
mod service;
pub mod service_app;
mod session_refresh;
mod step;
mod step_condition;
mod task_plan_approval;
mod tasks;
pub mod turn_app;
mod view;
mod wait;
pub mod workflow_engine_core;
pub mod workflow_plan;
mod workflows;

#[cfg(test)]
mod tests;

pub use agent::{AgentGrid, ProjectAccess, ProjectAccessWhen, ReadableProject, RestartOutcome};
pub use agent_effort::AgentEfforts;
pub use agent_prompt::{WORKFLOW_AGENT_VARIABLE_NAMES, WorkflowAgentContinueReason};
pub use agent_record::{AgentRecordInput, workflow_agent_session_record};
pub use catch_up::{CatchUp, ResumedSession};
pub use changed::{ChangedListener, ChangedWindow, ListenerId};
pub use engine::{EngineStats, StartBackoff, WorkflowEngine};
pub use error::WorkflowError;
pub use format::{
    board_task_label, describe_plan_approval_for_reply, describe_routes_for_reply, describe_state,
    describe_waits_for_reply, format_workflow, list_of,
};
pub use hang_check::INTERRUPT_LANDING_MS;
pub use lock_check::WorkflowMove;
pub use memory_gate::{
    GateDecision, GateHold, GateMemoryReading, PACE_MS, TURN_WAIT_MS, WorkflowMemoryGate,
};
pub use needs_owner::{WORKFLOW_NEEDS_OWNER_LINE, needs_owner_question};
pub use no_changes::{WORKFLOW_NO_CHANGES_LINE, no_changes_reason};
pub use nudge::{LandedSibling, NudgeInput, OpenShellFact, nudge_message};
pub use project_probe::ProjectProbe;
pub use recovery::{
    AttemptRunner, HOLD_RECHECK_MS, OUTAGE_RETRY_MS, PRESENCE_WINDOW_MS, RECOVERY_DELAYS_MS,
    RecoveryTarget, RowMove, StepPlace,
};
pub use recovery_state::{
    ForgetListener, HeldMove, HeldMoveKind, PendingNudge, RecoveryEntry, RecoveryStates,
    RecoveryVerdict, SharedRecovery, WORKING_WAIT_MS, WorkflowStepVerdict,
};
pub use reopen::ReopenRecord;
pub use service::{
    AddedTaskInput, DeletedWorkflow, FailedDeletion, LinkEndSelector, LinkedTasks,
    LinkedTasksInput, MAX_WORKFLOW_TASKS, NeverStartedDeletion, PauseOptions, PausedWorkflow,
    PlanInput, PlanLinkInput, PlannedTaskInput, ReleasedWorkflowTask, RemovalDependent,
    ResumedWorkflow, RunSettingsChange, SentBackTask, StartResult, TaskRoute, TaskRouteInput,
    TaskToSendBack, ViewTaskInput, WorkflowRemoval, merge_run_settings, run_settings_create_input,
    workflow_title_key,
};
pub use session_refresh::SessionRefresh;
pub use step::{
    HELD_MOVE_RELEASED_REASON, ReleasedMove, RowConditionAnswer, StepInput, StepOutcome,
    WORKFLOW_STEP_CHECK_ID, WorkflowStepResult,
};
pub use step_condition::{
    StepExitConditionHold, StepExitRow, StepExitVerdict, StepRoute, WorkflowBlocker,
    column_exit_rows, describe_step_route, forward_move_row_names, is_send_back_only,
    step_exit_verdict, workflow_blocker_conditions, workflow_step_condition,
};
pub use task_plan_approval::TaskOnBoard;
pub use tasks::{HiddenWorkflowTask, WorkflowTask, WorkflowTasksRead, hidden_boards_of};
pub use view::{DefaultRouteGate, WorkflowTaskView, WorkflowView};
pub use wait::PERSON_GATE_LINE;
pub use workflows::{Wake, Workflows};
