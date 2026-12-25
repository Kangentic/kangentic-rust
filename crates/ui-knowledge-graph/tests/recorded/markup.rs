//! What a component draws first, beside what the original drew.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::Case;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_knowledge_graph::app::use_knowledge_graph_app_provider;
use serde_json::{Value, json};

use crate::quiet_app::QuietApp;

#[path = "../../../ui-dialogs/tests/drawn/mod.rs"]
mod drawn;

/// A wait has just begun, as in the recordings, so no spinner shows yet.
struct Early;

impl Outside for Early {
    fn use_spinner_wait(&self) -> bool {
        false
    }
}

#[derive(Clone, Props)]
struct RootProps {
    data: Rc<Value>,
    show: Rc<dyn Fn() -> Element>,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(RootProps { data, show }: RootProps) -> Element {
    let quiet = use_hook(|| QuietApp::new(&data, Rc::default()));
    use_outside_provider(|| Rc::new(Early));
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

/// The markup, with this in the stores.
pub fn draw_with(data: Value, show: impl Fn() -> Element + 'static) -> String {
    let props = RootProps {
        data: Rc::new(data),
        show: Rc::new(show),
    };
    let mut page = VirtualDom::new_with_props(Root, props);
    page.rebuild_in_place();
    dioxus_ssr::render(&page)
}
