//! `ui-browser`'s example page: the port's side of the walks of `../original/walks.ts`, which `scripts/port-walk.ts`
//! plays. `../original/main.tsx` is the same stage around the original.

#[path = "../../../ui-common/examples/pages/outside.rs"]
mod outside;
#[path = "../../../ui-stores-board/examples/pages/quiet_app.rs"]
mod quiet_app;
mod stage;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![Page {
        name: "walks",
        show: stage::Walks,
    }];
    rsx! {
        Pages { pages }
    }
}
