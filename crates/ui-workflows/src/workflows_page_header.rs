//! The bar at the top of the Workflows page, with the button that moves the page to a window of its own.

use dioxus::prelude::*;
use kangentic_shared_types::{PopOutDescriptor, PopOutWorkflowsParams};
use kangentic_ui_common::app_chrome::PAGE_HEADER_CLASS;
use kangentic_ui_stores_board::pop_out::app::use_pop_out_app;
use kangentic_ui_stores_board::pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_stores_board::pop_out::read_descriptor::read_pop_out_descriptor;

#[component]
pub fn WorkflowsPageHeader(
    params: PopOutWorkflowsParams,
    children: Element,
    actions: Option<Element>,
) -> Element {
    let app = use_pop_out_app();
    if read_pop_out_descriptor(&*app.page).is_some() {
        return rsx! {
            div {
                class: "flex items-center gap-2 border-b border-edge flex-shrink-0 {PAGE_HEADER_CLASS}",
                "data-testid": "surface-header-workflows",
                div { class: "flex items-center gap-1.5 min-w-0 flex-1", {children} }
                {actions}
            }
        };
    }
    rsx! {
        DetachableSurfaceHeader {
            descriptor: PopOutDescriptor::Workflows(params),
            class: PAGE_HEADER_CLASS,
            actions,
            pop_out_labeled: true,
            {children}
        }
    }
}
