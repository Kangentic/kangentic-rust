//! What a workflow is opened from, for the way back.

use kangentic_shared_types::PopOutDescriptor;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;

use crate::app::WorkflowsApp;

/// What shows now. `None` on the Workflows page itself, and with no project open.
#[must_use]
pub fn current_workflow_origin(app: &WorkflowsApp) -> Option<WorkflowOrigin> {
    if app.board.workflows_page.get().page_open {
        return None;
    }
    let is_monitor_out = app
        .board
        .pop_outs
        .get()
        .is_open(&PopOutDescriptor::Monitor {});
    if app.monitor.get().monitor_open && !is_monitor_out {
        return Some(WorkflowOrigin::Monitor);
    }
    let project_id = app.board.project_id().filter(|id| !id.is_empty())?;
    Some(WorkflowOrigin::Board { project_id })
}
