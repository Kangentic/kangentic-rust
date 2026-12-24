//! The workflow a canvas shows, for what is drawn deep inside it.

use dioxus::prelude::*;
use kangentic_shared_types::WorkflowDetail;
use kangentic_ui_stores_board::Shared;

#[derive(Clone, Copy)]
struct WorkflowDetailContext(Memo<Shared<WorkflowDetail>>);

/// Gives the workflow to everything inside this component.
pub fn use_workflow_detail_provider(detail: &Shared<WorkflowDetail>) {
    let detail = detail.clone();
    let detail = use_memo(use_reactive!(|detail| detail));
    use_context_provider(|| WorkflowDetailContext(detail));
}

/// The workflow of the canvas around this component. Reading it draws the component again when it changes.
pub fn use_workflow_detail() -> Option<Memo<Shared<WorkflowDetail>>> {
    use_hook(|| try_consume_context::<WorkflowDetailContext>().map(|context| context.0))
}
