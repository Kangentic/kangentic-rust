//! Linked tasks that run on their own: `src/main/workflows/` of the original.
//!
//! **One thread.** The original runs on one thread and relies on it: nothing comes between two lines unless
//! there is an `await` between them. So nothing here is `Send`. One thread owns it all, with one
//! [`Timers`](kangentic_activity_tracking::Timers), and a caller on another thread sends it a message.
//!
//! **What another part of the app does** is a trait in [`app`], one for each part, so that they can be
//! connected one at a time. A database is handed out as an `Rc<Connection>`, and the repositories of
//! `kangentic-db-repositories` run on it.
//!
//! **No borrow of a `RefCell` lives across an `.await`, a call to a trait of [`app`] or a call to a
//! listener.** Each of those can come back into this crate.

mod agent_effort;
mod agent_record;
pub mod app;
mod format;
mod memory_gate;
mod needs_owner;
mod no_changes;
mod recovery_state;
mod step_condition;
mod view;

#[cfg(test)]
mod tests;

pub use agent_effort::AgentEfforts;
pub use agent_record::{AgentRecordInput, workflow_agent_session_record};
pub use format::{
    board_task_label, describe_plan_approval_for_reply, describe_routes_for_reply, describe_state,
    describe_waits_for_reply, format_workflow, list_of,
};
pub use memory_gate::{GateDecision, GateHold, GateMemoryReading, PACE_MS, TURN_WAIT_MS, WorkflowMemoryGate};
pub use needs_owner::{WORKFLOW_NEEDS_OWNER_LINE, needs_owner_question};
pub use no_changes::{WORKFLOW_NO_CHANGES_LINE, no_changes_reason};
pub use recovery_state::{
    ForgetListener, HeldMove, HeldMoveKind, PendingNudge, RecoveryEntry, RecoveryStates, RecoveryVerdict,
    SharedRecovery, WORKING_WAIT_MS, WorkflowStepVerdict,
};
pub use step_condition::{
    StepExitConditionHold, StepExitRow, StepExitVerdict, StepRoute, WorkflowBlocker, column_exit_rows,
    describe_step_route, forward_move_row_names, is_send_back_only, step_exit_verdict,
    workflow_blocker_conditions, workflow_step_condition,
};
pub use view::{DefaultRouteGate, WorkflowTaskView, WorkflowView};

/// The most tasks one workflow may hold.
pub const MAX_WORKFLOW_TASKS: usize = 100;
