//! What the end of an agent's turn means for its step.

pub(super) mod needs_owner;
pub(super) mod no_changes;
pub(super) mod prompt_facts;
pub(super) mod step;
pub(super) mod step_condition;
pub(super) mod task_plan_approval;
pub mod turn_app;
pub(super) mod wait;
