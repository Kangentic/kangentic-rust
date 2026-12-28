//! Draws a component in an app with the state a recording holds, and compares it with what the original drew.

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation};
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::drawn;
use crate::shared::{FakeApp, Queue};

/// What an app gives the components around it.
pub struct Around(pub FakeApp);

impl Outside for Around {
    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.0.app.configs.get().agent_list.to_vec()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.0.app.configs.get().global_config.automation.clone()
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        _: &CaughtError,
    ) {
        let asked = &self.0.window.asked;
        asked
            .borrow_mut()
            .push(("report", json!([area, operation])));
    }
}

#[derive(Clone)]
struct Draws {
    app: FakeApp,
    draw: Rc<dyn Fn(&FakeApp) -> Element>,
}

impl PartialEq for Draws {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn Shows(draws: Draws) -> Element {
    use_outside_provider(|| Rc::new(Around(draws.app.clone())));
    use_core_provider(|| Core::new(FakeCore::default()));
    draws.app.provide();
    (draws.draw)(&draws.app)
}

/// Runs `check` for every case, and prints each that differs.
pub fn each_case(recording: &str, check: impl Fn(&Case)) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| check(&case)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases of {recording} differ");
}

/// Compares what every case draws. `fill` readies the app before anything is drawn.
pub fn compare(
    recording: &str,
    fill: impl Fn(&Case, &FakeApp, &Queue),
    draw: impl Fn(&Case, &FakeApp) -> Element + Clone + 'static,
) {
    each_case(recording, |case| {
        let queue = Queue::default();
        let app = queue.app();
        fill(case, &app, &queue);
        let (given, draw) = (case.clone(), draw.clone());
        let draws = Draws {
            app,
            draw: Rc::new(move |app| draw(&given, app)),
        };
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { draws });
        page.rebuild_in_place();
        // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        case.assert_returns(&drawn::drawn(&dioxus_ssr::render(&page)));
    });
}

/// A property of the original, or `otherwise` when the case leaves it out.
pub fn given<T: DeserializeOwned>(props: &Value, name: &str, otherwise: T) -> T {
    match props.get(name) {
        Some(value) => serde_json::from_value(value.clone()).unwrap(),
        None => otherwise,
    }
}

pub fn text(props: &Value, name: &str) -> String {
    given(props, name, String::new())
}
