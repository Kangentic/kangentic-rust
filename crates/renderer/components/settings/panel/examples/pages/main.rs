//! The usage dashboard, the settings and the accounts, each on its own with made-up data.

mod accounts;
mod charts;
mod dashboard;
mod quiet_window;
mod settings_live;
mod settings_panel;
mod settings_pieces;
mod stage;
#[path = "../../../../../stores/board/examples/pages/quiet_app.rs"]
mod window_app;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::UsageDashboardStats;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_settings_panel::app::use_stats_accounts_app_provider;
use kangentic_ui_settings_panel::settings::accounts::account_login_dialog::AccountLoginDialog;
use kangentic_ui_settings_panel::settings::accounts::account_row_skeleton::AccountRowSkeleton;
use kangentic_ui_settings_panel::settings::lazy_settings_panel::SettingsPanel;
use kangentic_ui_settings_panel::stats::stats_dashboard_body::StatsDashboardBody;
use kangentic_ui_settings_panel::stats::stats_page::StatsPage;
use kangentic_ui_stores_board::pop_out::app::use_pop_out_app_provider;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use accounts::{ListedRow, LoginCase, PlainMeter, RowCase};
use charts::{CaseChart, Drawing, Input};
use dashboard::DashboardCase;
use quiet_window::{Answers, LoginTalk, quiet_app, quiet_app_with};
use settings_live::{LiveSettings, PageOutside};
use settings_panel::{NamedTabs, PanelCase};
use settings_pieces::Piece;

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
            name: "pieces",
            show: Pieces,
        },
        Page {
            name: "panel",
            show: Panel,
        },
        Page {
            name: "controls",
            show: Controls,
        },
        Page {
            name: "usage",
            show: Usage,
        },
        Page {
            name: "accounts",
            show: Rows,
        },
        Page {
            name: "login",
            show: Login,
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
    recorded.into_iter().map(|recorded| recorded.input).collect()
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

/// A recorded input without what was `undefined` in it.
fn plain(value: Value) -> Value {
    let is_missing = |member: &Value| member["$js"] == "undefined";
    match value {
        Value::Object(members) => {
            let members = members.into_iter().filter(|(_, member)| !is_missing(member));
            Value::Object(members.map(|(name, member)| (name, plain(member))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(plain).collect()),
        other => other,
    }
}

/// What the address says after `&<name>=`.
fn of_address(name: &str) -> Option<String> {
    let search = web_sys::window().and_then(|window| window.location().search().ok())?;
    let value = search
        .split('&')
        .find_map(|part| part.strip_prefix(name)?.strip_prefix('='));
    value.map(|value| value.replace("%20", " ").replace("%2C", ","))
}

fn case_index() -> usize {
    of_address("case")
        .and_then(|index| index.parse().ok())
        .unwrap_or_default()
}

/// The input of the case that `&case=<index>` of the address names, or of the first.
fn case_of_address<Case: DeserializeOwned>(recording: &str) -> Option<Case> {
    let index = case_index();
    let recording: Value = serde_json::from_str(recording).ok()?;
    let input = recording["cases"].get(index)?["input"].get(0)?;
    match serde_json::from_value(plain(input.clone())) {
        Ok(case) => Some(case),
        Err(error) => {
            web_sys::console::error_1(&error.to_string().into());
            None
        }
    }
}

/// The page of `examples/original/dashboard.html`.
#[component]
fn Dashboard() -> Element {
    let shown =
        use_hook(|| case_of_address::<DashboardCase>(include_str!("../../fixtures/dashboard-body.json")));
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

/// The names of the pieces, in the order of their recording. The dialog covers the page, so it is shown alone.
fn piece_names() -> Vec<String> {
    if let Some(alone) = of_address("piece") {
        return vec![alone];
    }
    let recording = serde_json::from_str::<Value>(include_str!("../../fixtures/settings-pieces.json"));
    let cases = recording.unwrap_or_default()["cases"].take();
    let names = cases.as_array().into_iter().flatten();
    let names = names.filter_map(|case| case["input"][0].as_str());
    names
        .filter(|name| *name != "editor")
        .map(str::to_owned)
        .collect()
}

/// The page of `examples/original/settings.html?page=pieces`.
#[component]
fn Pieces() -> Element {
    use_outside_provider(|| Rc::new(PageOutside));
    use_stats_accounts_app_provider(|| quiet_app(Answers::default()));
    let names = use_hook(piece_names);
    rsx! {
        div {
            class: "h-screen overflow-y-auto bg-surface p-4 space-y-4",
            "data-pieces": "true",
            for name in names {
                div { key: "{name}", style: "width: 600px", "data-piece": "{name}", Piece { name: name.clone() } }
            }
        }
    }
}

/// The page of `examples/original/settings.html?page=panel`.
#[component]
fn Panel() -> Element {
    use_outside_provider(|| Rc::new(PageOutside));
    let app = use_stats_accounts_app_provider(|| {
        let app = quiet_app_with(Answers::default(), Rc::new(NamedTabs));
        if let Some(shown) = case_of_address::<PanelCase>(include_str!("../../fixtures/settings-panel.json"))
        {
            shown.fill(&app);
        }
        app
    });
    let is_open = use_store(app.configs.store(), |state| state.settings_open);
    rsx! {
        if is_open {
            SettingsPanel {}
        }
    }
}

/// The page of `examples/original/settings.html?page=controls`.
#[component]
fn Controls() -> Element {
    use_outside_provider(|| Rc::new(PageOutside));
    use_stats_accounts_app_provider(|| quiet_app_with(Answers::default(), Rc::new(NamedTabs)));
    rsx! {
        LiveSettings {}
    }
}

/// The page of `examples/original/settings.html?page=usage`, around the first dashboard. With `&case=1` there is no
/// status bar.
#[component]
fn Usage() -> Element {
    let window = use_pop_out_app_provider(window_app::quiet_app);
    use_core_provider(|| window.core.clone());
    let app = use_stats_accounts_app_provider(|| {
        let recording: Value =
            serde_json::from_str(include_str!("../../fixtures/dashboard-body.json")).unwrap_or_default();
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

/// The named cases of a recording whose inputs are a name and a state.
fn named_cases<Case: DeserializeOwned>(recording: &str) -> Vec<(String, Case)> {
    let recording: Value = serde_json::from_str(recording).unwrap_or_default();
    let cases = recording["cases"].as_array().into_iter().flatten();
    let read = |case: &Value| {
        let name = case["input"][0].as_str()?.to_owned();
        let shown = serde_json::from_value(plain(case["input"][1].clone())).ok()?;
        Some((name, shown))
    };
    cases.filter_map(read).collect()
}

/// The page of `examples/original/settings.html?page=accounts`. What was clicked last shows in `data-acted`.
#[component]
fn Rows() -> Element {
    use_outside_provider(|| Rc::new(PageOutside));
    use_stats_accounts_app_provider(|| quiet_app_with(Answers::default(), Rc::new(PlainMeter)));
    let mut acted = use_signal(String::new);
    let onact = use_callback(move |what: &'static str| acted.set(what.to_owned()));
    let rows = use_hook(|| named_cases::<RowCase>(include_str!("../../fixtures/account-row.json")));
    rsx! {
        div {
            class: "h-screen overflow-y-auto bg-surface p-4 space-y-4",
            "data-acted": "{acted}",
            div { style: "width: 600px", "data-piece": "skeleton", AccountRowSkeleton {} }
            for (name , shown) in rows {
                div { key: "{name}", style: "width: 600px", "data-piece": "{name}", ListedRow { shown, onact } }
            }
        }
    }
}

/// Adds to `data-typed` of the page.
fn note_typed(data: &str) {
    let body = web_sys::window().and_then(|window| window.document()?.body());
    if let Some(body) = body {
        let typed = body.get_attribute("data-typed").unwrap_or_default();
        let data = serde_json::to_string(data).unwrap_or_default();
        drop(body.set_attribute("data-typed", &format!("{typed}{data}")));
    }
}

/// The page of `examples/original/settings.html?page=login`, with the sign-in that `&case=` names. The button
/// prints a line more, and with `&backlog=none` nobody can read what was printed before.
#[component]
fn Login() -> Element {
    let talk = use_hook(|| LoginTalk {
        backlog: of_address("backlog")
            .is_none()
            .then(|| "Opening your browser to sign in...\r\n".to_owned()),
        clipboard: Some("pasted code".to_owned()),
        typed: Some(note_typed),
        ..LoginTalk::default()
    });
    let terminal = talk.terminal.clone();
    use_outside_provider(|| Rc::new(PageOutside));
    use_stats_accounts_app_provider(|| {
        let answers = Answers {
            login: talk,
            ..Answers::default()
        };
        let app = quiet_app_with(answers, Rc::new(PlainMeter));
        let cases = named_cases::<LoginCase>(include_str!("../../fixtures/account-login-dialog.json"));
        if let Some((_, shown)) = cases.into_iter().nth(case_index()) {
            shown.fill(&app);
        }
        app
    });
    rsx! {
        button {
            onclick: move |_| {
                if let Some(hear) = &*terminal.borrow() {
                    hear("login", "one line more\r\n");
                }
            },
            "Print"
        }
        AccountLoginDialog {}
    }
}
