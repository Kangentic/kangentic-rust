//! `ui-common`'s example pages.

mod spike;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![Page {
        name: "spike",
        show: spike::Spike,
    }];
    rsx! {
        Pages { pages }
    }
}
