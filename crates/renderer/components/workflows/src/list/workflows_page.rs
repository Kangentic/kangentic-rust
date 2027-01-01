//! The Workflows page over the app's window. The title bar, the rail and the status bar stay in view.

use dioxus::prelude::*;
use kangentic_ui_common::layout::app_chrome::BESIDE_RAIL_CLASS;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::workflows_page::WorkflowsPageView;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::detail::workflow_back::workflows_page_back_blocked;
use crate::detail::workflows_detail_layer::WorkflowsDetailLayer;
use crate::list::workflows_page_body::WorkflowsPageBody;

/// Whether what is typed in has a use for Escape of its own.
fn keeps_escape(event: &web_sys::Event) -> bool {
    let target = event.target();
    let Some(target) = target.and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return false;
    };
    let field = target.closest("input, textarea, select, .xterm");
    target.is_content_editable() || field.is_ok_and(|field| field.is_some())
}

fn go_back(app: &WorkflowsApp, event: &web_sys::Event) {
    if !page::is_key(event, "Escape") || event.default_prevented() {
        return;
    }
    if workflows_page_back_blocked(app) || keeps_escape(event) {
        return;
    }
    let workflows_page = &app.board.workflows_page;
    if matches!(
        workflows_page.get().view,
        WorkflowsPageView::Workflow { .. }
    ) {
        workflows_page.show_list();
    } else {
        workflows_page.close();
    }
}

#[component]
pub fn WorkflowsPage() -> Element {
    let app = use_workflows_app();
    let status_bar_visible = use_store(app.board.configs.store(), |state| {
        state.config.status_bar_visible
    });
    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    use_effect_on((), move |()| {
        let document = page::document()?;
        Some(Listener::bubble(&document, "keydown", move |event| {
            go_back(&app, &event);
        }))
    });
    rsx! {
        div {
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} z-[42]",
            "data-testid": "workflows-page",
            "data-dismiss-layer": "workflows",
            div { class: "h-full bg-surface flex flex-col", WorkflowsPageBody {} }
            // The task windows over this page. They stand here, so they live only while the page does.
            WorkflowsDetailLayer { inset_class: "{BESIDE_RAIL_CLASS} {bottom}" }
        }
    }
}
