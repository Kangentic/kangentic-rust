use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::PopOutDescriptor;
use kangentic_ui_common::layout::app_chrome::{BESIDE_RAIL_CLASS, PAGE_HEADER_CLASS};
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHART_COLUMN;
use kangentic_ui_pop_out::detachable_surface_header::DetachableSurfaceHeader;

use super::lazy_stats_dashboard::LazyStatsDashboard;
use kangentic_ui_settings_panel::app::use_stats_accounts_app;

/// The Usage page, over the board and beside the rail.
#[component]
pub fn StatsPage() -> Element {
    let app = use_stats_accounts_app();
    let status_bar_visible =
        use_store(app.configs.store(), |state| state.config.status_bar_visible);
    page::use_document_bubble(true, "keydown", move |event| {
        // The settings are over this page, so Escape closes them first.
        if page::is_key(&event, "Escape") && !app.configs.get().settings_open {
            app.dashboard.close();
        }
    });
    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    rsx! {
        div {
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} z-[42]",
            "data-testid": "stats-page",
            div { class: "h-full bg-surface flex flex-col",
                DetachableSurfaceHeader {
                    descriptor: PopOutDescriptor::Stats {},
                    class: PAGE_HEADER_CLASS,
                    pop_out_labeled: true,
                    Icon { icon: CHART_COLUMN, size: 18.0, class: "text-fg-muted flex-shrink-0" }
                    h1 { class: "text-sm font-semibold text-fg", {t!("Usage")} }
                }
                LazyStatsDashboard {}
            }
        }
    }
}
