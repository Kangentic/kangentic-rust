//! The page of the main window: `AppLayout`, and over it why no project is open, which the original has no need of.

use dioxus::prelude::*;
use kangentic_ui_conversation::layout::app_layout::AppLayout;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::use_core;

use super::app::use_app;
use super::heard::TROUBLE;
use crate::messages::AskBuild;
use crate::page::nothing_to_see::nothing_to_see;

/// Says why there is nothing to see: the core has no project to open, or there is no core.
#[component]
fn Trouble() -> Element {
    let app = use_app();
    let core = use_core();
    let has_project = use_store(app.stores.projects.store(), |state| {
        state.current_project.is_some()
    });
    // What is followed says nothing when there is no core. An answer does.
    let is_there = use_resource(move || {
        let core = core.clone();
        async move { core.request(&AskBuild {}).await }
    });
    let no_core = match &*is_there.read() {
        Some(Err(failure)) => Some(failure.message.clone()),
        _ => None,
    };
    let Some(why) = nothing_to_see(TROUBLE(), no_core, has_project) else {
        return VNode::empty();
    };
    rsx! {
        p {
            class: "fixed bottom-0 left-0 right-0 z-[60] p-4 text-sm text-danger bg-surface",
            "data-testid": "trouble",
            {why}
        }
    }
}

#[component]
pub fn Page() -> Element {
    rsx! {
        AppLayout {}
        Trouble {}
    }
}
