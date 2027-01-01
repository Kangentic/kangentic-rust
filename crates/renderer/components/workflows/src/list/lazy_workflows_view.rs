//! One workflow inside its own error boundary. The original loads the view's code here and shows an empty page until
//! it is there. This program has all its code from the start, so there is nothing to wait for.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;

use crate::list::workflows_view::WorkflowsView;

#[component]
pub fn LazyWorkflowsView() -> Element {
    rsx! {
        PanelErrorBoundary { panel: "Workflows", message: t!("Failed to load the workflows"), WorkflowsView {} }
    }
}
