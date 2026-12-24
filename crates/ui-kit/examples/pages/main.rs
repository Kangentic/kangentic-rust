//! `ui-kit`'s own example pages.

mod board;
mod board_drag;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![Page {
        name: "board",
        show: board::Board,
    }];
    rsx! {
        Pages { pages }
    }
}
