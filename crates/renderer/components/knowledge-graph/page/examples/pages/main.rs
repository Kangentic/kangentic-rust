//! `ui-knowledge-graph`'s example pages. `../original/main.tsx` is the same stage made of the original's components,
//! and `&theme=light` shows another theme, as there.

mod cases;
mod look;
#[path = "../../../../common/examples/pages/outside.rs"]
mod outside;
mod quiet_app;
mod stage;
mod whole_page;
#[path = "../../../../../pop-out/examples/pages/quiet_app.rs"]
mod window_app;

use dioxus::prelude::*;
use kangentic_ui_common::page;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    use_hook(set_theme);
    let pages = vec![Page {
        name: "walks",
        show: stage::Walks,
    }];
    rsx! {
        Pages { pages }
    }
}

fn set_theme() {
    let Some(window) = page::window() else { return };
    let address = window.location().search().unwrap_or_default();
    let theme = address
        .split(['?', '&'])
        .find_map(|part| part.strip_prefix("theme="))
        .unwrap_or("night");
    if let Some(root) = window
        .document()
        .and_then(|document| document.document_element())
    {
        root.set_class_name(&format!("theme-{theme}"));
    }
}
