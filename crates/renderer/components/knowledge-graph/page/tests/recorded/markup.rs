//! What a component draws first, beside what the original drew.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::Case;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_knowledge_graph::app::use_knowledge_graph_app_provider;
use serde_json::{Value, json};

use crate::quiet_app::QuietApp;

#[path = "../../../../dialogs/forms/tests/drawn/mod.rs"]
mod drawn;

/// Whether a wait has gone on for so long that its spinner shows.
struct Wait(bool);

impl Outside for Wait {
    fn use_spinner_wait(&self) -> bool {
        self.0
    }
}

#[derive(Clone, Props)]
struct RootProps {
    data: Rc<Value>,
    waited: bool,
    show: Rc<dyn Fn() -> Element>,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(RootProps { data, waited, show }: RootProps) -> Element {
    let quiet = use_hook(|| QuietApp::new(&data, Rc::default()));
    use_outside_provider(|| Rc::new(Wait(waited)));
    use_core_provider(|| quiet.core.clone());
    use_knowledge_graph_app_provider(|| quiet.app.clone());
    show()
}

pub fn assert_drawn(case: &Case, show: impl Fn() -> Element + 'static) {
    assert_drawn_with(case, json!({}), show);
}

/// With this in the stores.
pub fn assert_drawn_with(case: &Case, data: Value, show: impl Fn() -> Element + 'static) {
    case.assert_returns(&drawn::drawn(&draw_with(data, show)));
}

/// Once its wait has gone on for long.
pub fn assert_drawn_after_a_wait(case: &Case, show: impl Fn() -> Element + 'static) {
    case.assert_returns(&drawn::drawn(&dioxus_ssr::render(&page(
        json!({}),
        true,
        show,
    ))));
}

/// The second drawing, with this between the two.
pub fn assert_drawn_after(
    case: &Case,
    between: impl FnOnce(),
    show: impl Fn() -> Element + 'static,
) {
    let mut page = page(json!({}), false, show);
    between();
    page.mark_dirty(ScopeId::APP);
    page.render_immediate(&mut dioxus::core::NoOpMutations);
    case.assert_returns(&drawn::drawn(&dioxus_ssr::render(&page)));
}

fn page(data: Value, waited: bool, show: impl Fn() -> Element + 'static) -> VirtualDom {
    let props = RootProps {
        data: Rc::new(data),
        waited,
        show: Rc::new(show),
    };
    let mut page = VirtualDom::new_with_props(Root, props);
    page.rebuild_in_place();
    page
}

/// The markup, with this in the stores.
pub fn draw_with(data: Value, show: impl Fn() -> Element + 'static) -> String {
    dioxus_ssr::render(&page(data, false, show))
}
