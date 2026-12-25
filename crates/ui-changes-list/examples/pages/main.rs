//! `ui-changes-list`'s example pages. `../original/main.tsx` is the same stage made of the original's components, and
//! `scripts/port-walk.ts` goes through the walks of `../original/walks.ts` on both.

#[path = "../../../ui-common/examples/pages/outside.rs"]
mod outside;
mod page;
#[expect(
    clippy::unwrap_used,
    reason = "the app of the tests, where data that does not read stops the page"
)]
#[path = "../../../ui-task-detail/tests/shared/mod.rs"]
mod shared;
#[path = "../../tests/shared/mod.rs"]
mod silence;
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
