//! The way back out of a workflow, and what holds it.

use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_shared_types::PopOutDescriptor;

use crate::app::WorkflowsApp;
use crate::show_project_board::show_project_board;
use crate::workflow_breadcrumb::WorkflowBackTarget;

pub fn go_to_workflow_back_target(app: &WorkflowsApp, target: &WorkflowBackTarget) {
    match target {
        WorkflowBackTarget::List => app.board.workflows_page.show_list(),
        WorkflowBackTarget::Project { project_id } => show_project_board(app, project_id, None),
        WorkflowBackTarget::Monitor => {
            let descriptor = PopOutDescriptor::Monitor {};
            if app.board.pop_outs.get().is_open(&descriptor) {
                drop(app.board.ask(pop_out::Focus { descriptor }));
                return;
            }
            app.board.workflows_page.close();
            app.monitor.open();
        }
    }
}

/// Whether something over the page takes Escape and the mouse's back button first.
#[must_use]
pub fn workflows_page_back_blocked(app: &WorkflowsApp) -> bool {
    app.board.configs.get().settings_open
        || !app.windows.get().windows.is_empty()
        || app.overlays.is_any_overlay_open()
}
