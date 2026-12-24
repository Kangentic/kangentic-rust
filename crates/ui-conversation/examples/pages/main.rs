//! `ui-conversation`'s example pages. `../original/main.tsx` is the same stage made of the original's components, and
//! `scripts/port-walk.ts` plays the walks of `../original/walks.ts` on both.

mod conversation;
mod layout;
#[path = "../../../ui-common/examples/pages/outside.rs"]
mod outside;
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
