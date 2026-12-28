//! What the form of a planned task starts with.

use kangentic_shared_domain::workflows::default_run_settings;
use kangentic_shared_types::{Number, WorkflowTaskRunSettings};

/// The parts of a planned task that its form shows.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowTaskInitial {
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
    pub priority: Number,
    pub project_id: Option<String>,
    pub existing_task_id: Option<String>,
    pub run_settings: WorkflowTaskRunSettings,
}

/// How the task runs, or how one runs that nobody changed anything of.
#[must_use]
pub fn run_settings_from(row: Option<&WorkflowTaskRunSettings>) -> WorkflowTaskRunSettings {
    row.cloned().unwrap_or_else(default_run_settings)
}

/// Whether the form has the rows of a planned task. A card that is on a board already has its own.
#[must_use]
pub fn shows_planned_task_rows(is_workflow: bool, initial: Option<&WorkflowTaskInitial>) -> bool {
    let card = initial.and_then(|initial| initial.existing_task_id.as_deref());
    is_workflow && card.is_none_or(str::is_empty)
}
