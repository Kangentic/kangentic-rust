//! The monitor's body, with a line in its place when it fails.
//!
//! Its code is loaded when it is first shown, with a skeleton until then.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::chunk;
use kangentic_ui_common::chunk_loader::{Chunk, Loaded};
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;

use crate::monitor_body::MonitorBody;

static MONITOR: Chunk<()> = chunk!("monitor", draw_monitor: ());

fn draw_monitor((): ()) -> Element {
    rsx! {
        MonitorBody {}
    }
}

#[component]
fn MonitorSkeleton() -> Element {
    // Written out, so no sum of fractions shows as `0.5499999999999999`.
    let opacities = ["1", "0.85", "0.7", "0.55"];
    rsx! {
        div { class: "flex-1 min-h-0 p-4 space-y-2", "data-testid": "monitor-lazy-skeleton",
            for opacity in opacities {
                div {
                    key: "{opacity}",
                    class: "h-28 rounded-lg bg-surface-hover animate-pulse",
                    style: "opacity:{opacity}",
                }
            }
        }
    }
}

#[component]
pub fn LazyMonitor() -> Element {
    rsx! {
        PanelErrorBoundary { panel: "agent monitor", message: t!("Failed to load the agent monitor"),
            Loaded { chunk: &MONITOR, given: (), waits: rsx! { MonitorSkeleton {} } }
        }
    }
}
