//! The monitor's body, with a line in its place when it fails.
//!
//! The original loads the body when it is first shown and has a skeleton until then. Here it is part of the app.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;

use crate::monitor::monitor_body::MonitorBody;

#[component]
pub fn LazyMonitor() -> Element {
    rsx! {
        PanelErrorBoundary { panel: "agent monitor", message: t!("Failed to load the agent monitor"), MonitorBody {} }
    }
}
