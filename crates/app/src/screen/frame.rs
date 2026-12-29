//! The page of the main window: `AppLayout`, and over it why no project is open, which the original has no need of.

use dioxus::prelude::*;
use kangentic_ui_conversation::layout::app_layout::AppLayout;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::use_core;

use super::app::use_app;
use super::heard::TROUBLE;
use crate::messages::AskBuild;

/// Once a project is open there is something to see, whatever the start said.
fn nothing_to_see(
    trouble: Option<String>,
    no_core: Option<String>,
    has_project: bool,
) -> Option<String> {
    trouble.or(no_core).filter(|_| !has_project)
}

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

#[cfg(test)]
mod tests {
    use super::nothing_to_see;

    #[test]
    fn the_text_over_the_board_goes_once_a_project_is_open() {
        let [start, core] = ["the start", "no core"].map(|why| Some(why.to_owned()));
        assert_eq!(nothing_to_see(start.clone(), core.clone(), false), start);
        assert_eq!(nothing_to_see(None, core.clone(), false), core);
        assert_eq!(nothing_to_see(start, core, true), None);
    }
}
