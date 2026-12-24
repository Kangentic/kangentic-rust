//! `ui-backlog`'s example pages. `../original/main.tsx` has the same pages made of the original's components, with
//! the same names and data.

mod issues;
#[path = "../../../ui-common/examples/pages/outside.rs"]
mod outside;
mod stage;
mod walks;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    use_outside_provider(|| Rc::new(outside::Example::default()));
    use_core_provider(|| {
        let fake = FakeCore::default();
        issues::answer(&fake);
        Core::new(fake)
    });
    let pages = vec![
        Page {
            name: "issues",
            show: issues::Issues,
        },
        Page {
            name: "walks",
            show: walks::Walks,
        },
    ];
    rsx! {
        Pages { pages }
    }
}

/// One thing to compare, by the name it has in the original's page.
#[component]
fn Case(name: &'static str, children: Element) -> Element {
    rsx! {
        section { "data-case": name, style: "width: 480px; padding: 12px;", {children} }
    }
}
