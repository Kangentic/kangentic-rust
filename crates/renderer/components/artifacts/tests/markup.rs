//! What each component draws first, beside what the original draws with the same props and stores. The cases are the
//! walks of `examples/original/walks.ts`.

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use draws::{Drawing, Drawn, Told, WithSetKeys, fill};
use kangentic_port_fixtures::load;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_kit::link::use_core_provider;
use outside::Example;
use shared::Queue;

#[expect(
    clippy::expect_used,
    reason = "markup that does not read fails its test"
)]
#[path = "../../dialogs/forms/tests/drawn/mod.rs"]
mod drawn;
#[path = "shared/draws.rs"]
mod draws;
#[path = "../../common/examples/pages/outside.rs"]
mod outside;
use crate::shared;

#[component]
fn Shows(drawing: Drawing) -> Element {
    let app = use_hook(|| {
        let app = Queue::default().app();
        fill(&app, &drawing.state);
        app
    });
    use_outside_provider(|| {
        Rc::new(WithSetKeys {
            example: Example::default(),
            config: app.app.configs.store().clone(),
        })
    });
    use_core_provider(|| app.app.core.clone());
    app.provide();
    let told = use_callback(|_| {});
    use_context_provider(|| Told(told));
    rsx! {
        Drawn { draw: drawing.draw, props: drawing.props }
    }
}

/// A recording has no address for a picture of the mascot, and here it is a path of this computer.
fn without_mascot_address(piece: String) -> String {
    if !piece.contains("overseer-frame") {
        return piece;
    }
    let parts = piece.split(" | ").filter(|part| !part.starts_with("src="));
    parts.collect::<Vec<_>>().join(" | ")
}

#[test]
fn a_component_draws_what_the_original_draws() {
    check("markup");
}

/// With the sign of a Designer that works, and without one.
#[test]
fn a_view_draws_what_the_original_draws() {
    check("newer/view-markup");
}

fn check(recording: &str) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let drawing = case.argument(0);
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { drawing });
        page.rebuild_in_place();
        // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        let drawn: Vec<String> = drawn::drawn(&dioxus_ssr::render(&page))
            .into_iter()
            .map(without_mascot_address)
            .collect();
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}
