//! `ui-settings-tabs`'s example pages. `../original/main.tsx` is the same stage made of the original's tabs, and
//! `scripts/port-walk.ts` plays `../original/walks.ts` on both.

#[allow(
    clippy::panic,
    clippy::unwrap_used,
    reason = "it is of the tests of that crate"
)]
#[path = "../../../../artifacts/tests/shared/mod.rs"]
mod artifacts;
mod board_desk;
mod desk;
#[allow(clippy::unwrap_used, reason = "it is of the tests of that crate")]
#[path = "../../../../dialogs/forms/tests/shared/mod.rs"]
mod dialogs;
#[path = "../../../../board/examples/pages/app/keyboard.rs"]
mod keyboard;
#[path = "../../../../common/examples/pages/outside.rs"]
mod outside;
mod shown_tabs;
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
