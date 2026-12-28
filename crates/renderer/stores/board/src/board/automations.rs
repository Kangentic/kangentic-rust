//! The automations of the board's columns.

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AutomationRunAgainResult, AutomationWriteInput, ColumnAutomation, Swimlane,
};
use serde::{Deserialize, Serialize};

use super::Board;
use super::state::BoardState;
use super::structural_sharing::keep_if_same_json;
use crate::flow::Running;
use crate::window::InProject;

/// How many automations of a column run at each of its three moments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationCounts {
    pub enter: usize,
    pub turn_end: usize,
    pub exit: usize,
}

/// Counts a column's automations. `count` is `runnableAutomationCounts` over the drafts of the rows it gets
/// (`toDraft`), with what the column's agent can report.
#[must_use]
pub fn select_automation_counts(
    state: &BoardState,
    swimlane_id: &str,
    count: impl FnOnce(&[&ColumnAutomation], &Swimlane) -> AutomationCounts,
) -> AutomationCounts {
    let Some(column) = state.swimlanes.iter().find(|lane| lane.id == swimlane_id) else {
        return AutomationCounts::default();
    };
    let rows: Vec<&ColumnAutomation> = state
        .automations
        .iter()
        .filter(|row| row.swimlane_id == swimlane_id)
        .collect();
    count(&rows, column)
}

impl Board {
    pub fn load_automations(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.window().current_project_id();
            // When it fails, the last list stays.
            let Ok(automations) = board.window().list_automations(project_id.as_deref()).await
            else {
                return;
            };
            if board.is_open(project_id.as_deref()) {
                board.set(|state| {
                    state.automations = keep_if_same_json(&state.automations, automations);
                    state.automations_loaded = true;
                });
            }
        })
    }

    /// Saves the whole list of a column's automations.
    pub fn replace_automations_for_column(
        &self,
        swimlane_id: &str,
        automations: Vec<AutomationWriteInput>,
        project: InProject,
    ) -> Running<Result<(), CaughtError>> {
        let (board, swimlane_id) = (self.clone(), swimlane_id.to_owned());
        self.start(async move {
            let project_id = board.project_id(project);
            let project_id = project_id.as_deref();
            board
                .window()
                .replace_automations_for_column(&swimlane_id, &automations, project_id)
                .await?;
            if project_id.is_some_and(|id| !id.is_empty()) && !board.is_open(project_id) {
                board.invalidate(project_id);
            } else {
                board.load_automations().await;
            }
            Ok(())
        })
    }

    pub fn run_automation_again(
        &self,
        automation_id: &str,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Running<Result<AutomationRunAgainResult, CaughtError>> {
        self.start(
            self.window()
                .run_automation_again(automation_id, task_id, project_id),
        )
    }
}
