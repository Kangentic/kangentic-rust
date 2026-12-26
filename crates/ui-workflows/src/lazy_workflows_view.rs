//! One workflow inside its own error boundary. Its code is loaded when it is first opened, with an empty page until it is
//! there.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::chunk;
use kangentic_ui_common::chunk_loader::{Chunk, Loaded};
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;

use crate::workflows_view::WorkflowsView;

static WORKFLOWS: Chunk<()> = chunk!("workflows", draw_workflows: ());

fn draw_workflows((): ()) -> Element {
    rsx! {
        WorkflowsView {}
    }
}

#[component]
fn WorkflowsSkeleton() -> Element {
    rsx! {
        div { class: "h-full bg-surface", "data-testid": "workflows-skeleton" }
    }
}

#[component]
pub fn LazyWorkflowsView() -> Element {
    rsx! {
        PanelErrorBoundary { panel: "Workflows", message: t!("Failed to load the workflows"),
            Loaded { chunk: &WORKFLOWS, given: (), waits: rsx! { WorkflowsSkeleton {} } }
        }
    }
}
