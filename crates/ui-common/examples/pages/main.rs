//! `ui-common`'s example pages.

mod components;
mod outside;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![Page {
        name: "components",
        show: components::Components,
    }];
    rsx! {
        Pages { pages }
    }
}
