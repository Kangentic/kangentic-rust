//! The dashboard inside the boundary that catches its errors.
//!
//! The original loads its code when it is first opened, and shows [`StatsDashboardSkeleton`] until then. The port is
//! one program with nothing left to load, so it never waits and `warmStatsDashboard` has nothing to do.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;

use super::stats_dashboard_body::StatsDashboardBody;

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
            StatsDashboardBody {}
        }
    }
}
