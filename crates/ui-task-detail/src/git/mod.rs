//! What a person does with git from a task: `src/renderer/components/dialogs/git/`.
//!
//! These need a `GitWorkStates` and a `BaseRefs` of `ui-hooks` in the context.

pub mod commit_dialog;
pub mod create_pull_request_dialog;
pub mod draft_text_field;
pub mod git_badge;
pub mod git_menu_items;
pub mod use_git_actions;
pub mod use_staging_actions;

use dioxus::prelude::*;
use kangentic_ui_common::Portal;

/// `createPortal(dialog, document.body)`. The element around the dialog has no box of its own.
#[component]
fn AtPageEnd(children: Element) -> Element {
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| rsx! {
                div { class: "contents", ..portal, {children.clone()} }
            },
        }
    }
}
