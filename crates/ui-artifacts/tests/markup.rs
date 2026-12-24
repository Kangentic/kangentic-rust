//! What each component draws first, beside what the original draws with the same props and stores. The cases are the
//! walks of `examples/original/walks.ts`.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use draws::{Drawing, Drawn, Told, fill};
use kangentic_port_fixtures::load;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_kit::link::use_core_provider;
use outside::Example;
use shared::Queue;

#[expect(clippy::expect_used, reason = "markup that does not read fails its test")]
#[path = "../../ui-dialogs/tests/drawn/mod.rs"]
mod drawn;
#[path = "shared/draws.rs"]
mod draws;
#[path = "../../ui-common/examples/pages/outside.rs"]
mod outside;
mod shared;

#[component]
fn Shows(drawing: Drawing) -> Element {
    use_outside_provider(|| Rc::new(Example::default()));
    let app = use_hook(|| {
        let app = Queue::default().app();
        fill(&app, &drawing.state);
        app
    });
    use_core_provider(|| app.app.core.clone());
    app.provide();
    let told = use_callback(|_| {});
    use_context_provider(|| Told(told));
    rsx! {
        Drawn { draw: drawing.draw, props: drawing.props }
    }
}

#[test]
fn a_component_draws_what_the_original_draws() {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), "markup") {
        let drawing = case.argument(0);
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { drawing });
        page.rebuild_in_place();
        // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        let drawn = drawn::drawn(&dioxus_ssr::render(&page));
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}
