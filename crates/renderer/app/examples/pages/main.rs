//! `ui-app`'s example pages. `../original/main.tsx` is the same stage made of the original's hooks, and
//! `scripts/port-walk.ts` goes through the walks of `../original/walks.ts` on both.

mod app;
#[expect(
    clippy::unwrap_used,
    reason = "a list that does not read stops the page"
)]
#[path = "../../tests/shared/messages.rs"]
mod messages;
#[path = "../../../components/common/examples/pages/outside.rs"]
mod outside;
mod stage;
mod terminal;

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
