//! `ui-task-detail`'s example pages: the recorded scenes of the tests, in a browser.
//!
//! `?page=task-detail-body&case=3&step=5` shows a scene after its step. Without a step it shows the first drawing.
//! `../original/` has the same scenes made of the original's components, and `../original/compare.ts` plays both.
//!
//! Styles are made for the classes that stand in `src` and here, not in `tests`. The tests' stand-in for a file's
//! status has some of its own: `text-green-400 text-modified text-red-400 text-blue-400 text-green-300`.
#![expect(clippy::unwrap_used, reason = "an example page fails by panicking")]
#![allow(
    unused_imports,
    dead_code,
    reason = "the tests use the rest of these files"
)]

#[path = "../../tests/recorded/body.rs"]
mod body;
#[path = "../../../../../common/examples/pages/outside.rs"]
mod common;
#[path = "../../tests/recorded/completed.rs"]
mod completed;
#[path = "../../tests/recorded/form.rs"]
mod form;
#[path = "../../tests/recorded/git.rs"]
mod git;
#[path = "../../tests/recorded/header.rs"]
mod header;
#[path = "../../tests/recorded/linear.rs"]
mod linear;
mod outside;
mod scenes;
#[path = "../../tests/shared/mod.rs"]
mod shared;
#[path = "../../tests/recorded/stage.rs"]
mod stage;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};
use scenes::{Recorded, Scenes};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

/// One page for each recording of a component.
macro_rules! pages {
    ($($recording:literal => $shown:expr,)*) => {
        vec![$(Page {
            name: $recording,
            show: || {
                let text = include_str!(concat!("../../fixtures/", $recording, ".json"));
                rsx! {
                    Scenes { of: Recorded { text, shown: $shown } }
                }
            },
        }),*]
    };
}

fn app() -> Element {
    let pages = pages! {
        "task-detail-body" => body::BODY,
        "body-parts" => body::PARTS,
        "queued-placeholder" => body::QUEUED,
        "completed-task-view" => completed::COMPLETED,
        "git-actions" => git::ACTIONS,
        "staging-actions" => git::STAGING,
        "task-detail-header" => header::HEADER,
        "task-detail-menu" => header::HEADER,
        "task-detail-edit-form" => form::FORM,
        "edit-form-issues" => form::FORM,
        "edit-form-asked" => form::FORM,
        "linear-setup-dialog" => linear::SETUP,
        "linear-team-picker" => linear::PICKER,
    };
    rsx! {
        Pages { pages }
    }
}
