//! A page with what the inspection server reads on its `window`, and something in it that changes.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_devtools_screens::app::{DevtoolsApp, use_devtools_app_provider};
use kangentic_devtools_screens::renderer::install::{DevtoolsBootstrap, InspectedTerminals};
use kangentic_devtools_screens::renderer::state_mirror::PreviewStores;
use kangentic_devtools_screens::renderer::web::WebPage;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{
    RendererTraceEvent, TerminalGridReport, TerminalGridRows, TerminalRect,
};
use kangentic_ui_utils_text::terminal::scroll_latency_probe::{
    ArmedWindow, RendererRoundTripReading,
};
use kangentic_ui_utils_text::terminal::terminal_webgl::TerminalRendererStatus;

/// A page without a terminal.
struct NoTerminals;

impl InspectedTerminals for NoTerminals {
    fn grids(&self) -> Vec<TerminalGridReport> {
        Vec::new()
    }

    fn grid_rows(&self, _: &str) -> Vec<TerminalGridRows> {
        Vec::new()
    }

    fn trace(&self) -> Vec<RendererTraceEvent> {
        Vec::new()
    }

    fn rect(&self, _: &str) -> Option<TerminalRect> {
        None
    }

    fn focus(&self, _: &str) -> bool {
        false
    }

    fn renderers(&self) -> IndexMap<String, TerminalRendererStatus> {
        IndexMap::new()
    }

    fn arm_latency_probe(&self, duration_ms: f64) -> ArmedWindow {
        ArmedWindow {
            armed_at: 0.0,
            armed_until: duration_ms,
        }
    }

    fn read_latency_probe(&self, time_origin: f64) -> RendererRoundTripReading {
        RendererRoundTripReading {
            armed_at: None,
            armed_until: 0.0,
            now: 0.0,
            time_origin,
            events: Vec::new(),
            dropped_events: 0,
        }
    }
}

#[component]
pub fn Inspected() -> Element {
    use_devtools_app_provider(|| {
        DevtoolsApp::new(
            PreviewStores::default(),
            Rc::new(NoTerminals),
            Rc::new(WebPage),
        )
    });
    let mut count = use_signal(|| 0);
    let mut is_inspected = use_signal(|| true);
    rsx! {
        if is_inspected() {
            DevtoolsBootstrap {}
        }
        button { "data-testid": "count", onclick: move |_| count += 1, "Count" }
        button { "data-testid": "inspect", onclick: move |_| is_inspected.toggle(), "Inspect" }
        ul {
            for number in 0..count() {
                Counted { key: "{number}", number }
            }
        }
    }
}

#[component]
fn Counted(number: i32) -> Element {
    rsx! {
        li { "data-counted": "{number}", "{number}" }
    }
}
