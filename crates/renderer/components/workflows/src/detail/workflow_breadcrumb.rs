//! What the path above a workflow starts with, and where Back goes.

use indexmap::IndexMap;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FirstCrumb {
    Monitor,
    Project { project_id: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstCrumbInput {
    pub origin: Option<WorkflowOrigin>,
    /// The page is in a window of its own.
    pub detached: bool,
    pub current_project_id: Option<String>,
    pub home_project_id: String,
    pub project_names: IndexMap<String, String>,
    pub workflow_on_current_board: bool,
}

/// `None` when there is nothing to go back to, or its name is not known.
#[must_use]
pub fn resolve_first_crumb(input: &FirstCrumbInput) -> Option<FirstCrumb> {
    if input.detached {
        return None;
    }
    let current = input.current_project_id.as_ref();
    let current = current.filter(|id| input.workflow_on_current_board && !id.is_empty());
    let project_id = match &input.origin {
        Some(WorkflowOrigin::Monitor) => return Some(FirstCrumb::Monitor),
        Some(WorkflowOrigin::Board { project_id }) => project_id,
        None => current.unwrap_or(&input.home_project_id),
    };
    Some(FirstCrumb::Project {
        project_id: project_id.clone(),
        name: input.project_names.get(project_id)?.clone(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorkflowBackTarget {
    List,
    Monitor,
    Project { project_id: String },
}

#[must_use]
pub fn first_crumb_back_target(crumb: &FirstCrumb) -> WorkflowBackTarget {
    match crumb {
        FirstCrumb::Monitor => WorkflowBackTarget::Monitor,
        FirstCrumb::Project { project_id, .. } => WorkflowBackTarget::Project {
            project_id: project_id.clone(),
        },
    }
}

#[must_use]
pub fn page_back_target(
    origin: Option<&WorkflowOrigin>,
    detached: bool,
    is_known_project: impl FnOnce(&str) -> bool,
) -> WorkflowBackTarget {
    match origin {
        Some(WorkflowOrigin::Monitor) if !detached => WorkflowBackTarget::Monitor,
        Some(WorkflowOrigin::Board { project_id }) if !detached && is_known_project(project_id) => {
            WorkflowBackTarget::Project {
                project_id: project_id.clone(),
            }
        }
        _ => WorkflowBackTarget::List,
    }
}

/// The name of a workflow keeps this much room before another part of the path goes.
pub const BREADCRUMB_NAME_FLOOR_PX: f64 = 120.0;

#[must_use]
pub fn breadcrumb_name_room(natural_name_width: f64) -> f64 {
    natural_name_width.min(BREADCRUMB_NAME_FLOOR_PX)
}

pub const BREADCRUMB_STEP_COUNT: usize = 3;
pub const CRUMB_STEP_ATTRIBUTE: &str = "data-crumb-step";

#[must_use]
pub fn breadcrumb_step_attributes(step: usize) -> [(&'static str, Option<String>); 3] {
    let mark = |is_on: bool| is_on.then(String::new);
    [
        (CRUMB_STEP_ATTRIBUTE, Some(step.to_string())),
        ("data-collapse-origin", mark(step >= 1)),
        ("data-collapse-workflows", mark(step >= 2)),
    ]
}
