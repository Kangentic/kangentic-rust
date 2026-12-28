//! The usage dashboard and its charts, each on its own with made-up data. The walks play the settings too.

#[path = "../../../settings/panel/examples/pages/accounts.rs"]
mod accounts;
#[path = "../../../settings/panel/examples/pages/cases.rs"]
mod cases;
mod charts;
mod dashboard;
#[path = "../../../settings/panel/examples/pages/quiet_window.rs"]
mod quiet_window;
#[path = "../../../settings/panel/examples/pages/settings_live.rs"]
mod settings_live;
mod stage;
#[path = "../../../../pop-out/examples/pages/quiet_app.rs"]
mod window_app;

use dioxus::prelude::*;
use kangentic_shared_types::UsageDashboardStats;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_pop_out::app::use_pop_out_app_provider;
use kangentic_ui_settings_panel::app::use_stats_accounts_app_provider;
use kangentic_ui_stats::stats_dashboard_body::StatsDashboardBody;
use kangentic_ui_stats::stats_page::StatsPage;
use serde::Deserialize;
use serde_json::Value;

use cases::{case_index, case_of_address, plain};
use charts::{CaseChart, Drawing, Input};
use dashboard::DashboardCase;
use quiet_window::{Answers, quiet_app};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![
        Page {
            name: "charts",
            show: Charts,
        },
        Page {
            name: "dashboard",
            show: Dashboard,
        },
        Page {
            name: "usage",
            show: Usage,
        },
        Page {
            name: "walks",
            show: stage::Walks,
        },
    ];
    rsx! {
        Pages { pages }
    }
}

fn cases() -> Vec<Input> {
    #[derive(Deserialize)]
    struct Recorded {
        input: Input,
    }
    let recorded: Vec<Recorded> =
        serde_json::from_str(include_str!("../../fixtures/drawn/charts.json")).unwrap_or_default();
    recorded
        .into_iter()
        .map(|recorded| recorded.input)
        .collect()
}

/// The same chart a while later: what was first is gone, and the values are others.
fn later(mut input: Input) -> Input {
    match &mut input.drawing {
        Drawing::Bar { rows, .. } => {
            rows.reverse();
            let times: Vec<f64> = rows.iter().rev().map(|row| row.x).collect();
            for (row, x) in rows.iter_mut().zip(times) {
                row.x = x;
            }
            rows.pop();
        }
        Drawing::Area { points, .. } | Drawing::Spark { points } => {
            let values: Vec<f64> = points.iter().rev().map(|point| point.y).collect();
            for (point, y) in points.iter_mut().zip(values) {
                point.y = y;
            }
        }
        Drawing::Donut { slices, .. } => slices.reverse(),
    }
    input
}

/// The page of `examples/original/charts.html`, and a button that changes the numbers. The bucket that was
/// clicked last shows in `data-clicked`.
#[component]
fn Charts() -> Element {
    let mut is_later = use_signal(|| false);
    let mut clicked = use_signal(String::new);
    let cases = use_hook(cases);
    rsx! {
        button {
            class: "fixed right-2 bottom-2 z-20 text-xs text-fg-muted",
            onclick: move |_| is_later.toggle(),
            "Other numbers"
        }
        div {
            class: "flex flex-wrap gap-4 p-4 h-screen overflow-y-auto",
            "data-clicked": "{clicked}",
            for input in cases {
                div {
                    key: "{input.name}",
                    style: "width: {input.width}px; height: {input.height}px;",
                    "data-case": "{input.name}",
                    CaseChart {
                        input: if is_later() { later(input.clone()) } else { input.clone() },
                        animate: true,
                        onclicked: move |bucket: f64| clicked.set(bucket.to_string()),
                    }
                }
            }
        }
    }
}

/// The page of `examples/original/dashboard.html`.
#[component]
fn Dashboard() -> Element {
    let shown = use_hook(|| {
        case_of_address::<DashboardCase>(include_str!("../../fixtures/dashboard-body.json"))
    });
    let Some(shown) = shown else {
        return rsx! { "no such case" };
    };
    let name = shown.name.clone();
    use_stats_accounts_app_provider(|| {
        let app = quiet_app(Answers {
            // An answer with the flag is never kept, and the page would stay a placeholder.
            stats: shown.payload.clone().map(|payload| UsageDashboardStats {
                index_restarting: None,
                ..payload
            }),
            ..Answers::default()
        });
        shown.fill(&app);
        app
    });
    rsx! {
        div { class: "h-screen flex flex-col bg-surface", "data-dashboard": "{name}", StatsDashboardBody {} }
    }
}

/// The page of `settings/panel/examples/original/settings.html?page=usage`, around the first dashboard. With `&case=1` there is no
/// status bar.
#[component]
fn Usage() -> Element {
    let window = use_pop_out_app_provider(window_app::quiet_app);
    use_core_provider(|| window.core.clone());
    let app = use_stats_accounts_app_provider(|| {
        let recording: Value =
            serde_json::from_str(include_str!("../../fixtures/dashboard-body.json"))
                .unwrap_or_default();
        let input = plain(recording["cases"][0]["input"][0].clone());
        let shown = serde_json::from_value::<DashboardCase>(input).ok();
        let app = quiet_app(Answers {
            stats: shown.as_ref().and_then(|shown| shown.payload.clone()),
            ..Answers::default()
        });
        if let Some(shown) = shown {
            shown.fill(&app);
        }
        app.configs.set(|state| {
            let mut config = (*state.config).clone();
            config.status_bar_visible = case_index() != 1;
            state.config = config.into();
        });
        app
    });
    let is_open = use_store(app.dashboard.store(), |state| state.stats_open);
    rsx! {
        if is_open {
            StatsPage {}
        }
    }
}
