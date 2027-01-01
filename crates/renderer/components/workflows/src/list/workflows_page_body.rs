//! What the Workflows page shows, in the app's window and in a window of its own: the list, or one workflow.

use dioxus::prelude::*;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::workflows_page::WorkflowsPageView;

use crate::app::use_workflows_app;
use crate::list::lazy_workflows_view::LazyWorkflowsView;
use crate::list::workflows_list_body::WorkflowsListBody;

#[component]
pub fn WorkflowsPageBody() -> Element {
    let app = use_workflows_app();
    let shows_workflow = use_store(app.board.workflows_page.store(), |state| {
        matches!(state.view, WorkflowsPageView::Workflow { .. })
    });
    rsx! {
        if shows_workflow {
            LazyWorkflowsView {}
        } else {
            WorkflowsListBody {}
        }
    }
}
