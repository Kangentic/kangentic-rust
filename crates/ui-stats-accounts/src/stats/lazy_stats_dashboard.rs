//! The dashboard inside the boundary that catches its errors.
//!
//! Its code is loaded when it is first opened, with [`StatsDashboardSkeleton`] until then. The original also loads it
//! once the app is idle, and here it is not in memory before somebody needs it: it comes out of the program, in
//! milliseconds.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::chunk;
use kangentic_ui_common::chunk_loader::{Chunk, Loaded};
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;

use super::stats_dashboard_body::StatsDashboardBody;

static STATS: Chunk<()> = chunk!("stats", draw_stats: ());

fn draw_stats((): ()) -> Element {
    rsx! {
        StatsDashboardBody {}
    }
}

/// `1 - index * step`, as JavaScript writes the sum.
fn fades(from: f64, step: f64, count: u8) -> impl Iterator<Item = f64> {
    (0..count).map(move |index| from - f64::from(index) * step)
}

/// The shape of the dashboard, for a window that has to wait before it can show it.
#[component]
pub fn StatsDashboardSkeleton() -> Element {
    rsx! {
        div {
            class: "flex-1 min-h-0 overflow-hidden p-4 space-y-4",
            "data-testid": "stats-dashboard-skeleton",
            div { class: "flex items-center gap-2",
                for (index , opacity) in fades(1.0, 0.15, 4).enumerate() {
                    div {
                        key: "{index}",
                        class: "h-7 w-24 rounded-full bg-surface-hover animate-pulse",
                        style: "opacity:{opacity}",
                    }
                }
            }
            div { class: "grid grid-cols-2 lg:grid-cols-4 gap-3",
                for (index , opacity) in fades(1.0, 0.1, 4).enumerate() {
                    div {
                        key: "{index}",
                        class: "h-20 rounded-lg bg-surface-hover animate-pulse",
                        style: "opacity:{opacity}",
                    }
                }
            }
            div { class: "grid grid-cols-1 lg:grid-cols-2 gap-3",
                for (index , opacity) in fades(0.9, 0.15, 2).enumerate() {
                    div {
                        key: "{index}",
                        class: "h-56 rounded-lg bg-surface-hover animate-pulse",
                        style: "opacity:{opacity}",
                    }
                }
            }
            div { class: "grid grid-cols-1 lg:grid-cols-3 gap-3",
                for (index , opacity) in fades(0.8, 0.1, 3).enumerate() {
                    div {
                        key: "{index}",
                        class: "h-40 rounded-lg bg-surface-hover animate-pulse",
                        style: "opacity:{opacity}",
                    }
                }
            }
        }
    }
}

#[component]
pub fn LazyStatsDashboard() -> Element {
    rsx! {
        PanelErrorBoundary {
            panel: "usage dashboard",
            message: t!("Failed to load the usage dashboard"),
            Loaded { chunk: &STATS, given: (), waits: rsx! { StatsDashboardSkeleton {} } }
        }
    }
}
