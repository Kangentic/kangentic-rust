//! What a component draws first, beside what the original drew.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::Case;
use kangentic_ui_knowledge_graph::app::use_knowledge_graph_app_provider;

use crate::quiet_app::quiet_app;

#[path = "../../../ui-dialogs/tests/drawn/mod.rs"]
mod drawn;

#[derive(Clone, Props)]
struct RootProps {
    show: Rc<dyn Fn() -> Element>,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(RootProps { show }: RootProps) -> Element {
    use_knowledge_graph_app_provider(quiet_app);
    show()
}

pub fn assert_drawn(case: &Case, show: impl Fn() -> Element + 'static) {
    let mut page = VirtualDom::new_with_props(Root, RootProps { show: Rc::new(show) });
    page.rebuild_in_place();
    case.assert_returns(&drawn::drawn(&dioxus_ssr::render(&page)));
}
