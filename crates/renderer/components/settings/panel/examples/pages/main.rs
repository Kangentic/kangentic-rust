//! The settings and the accounts, each on its own with made-up data.

mod accounts;
mod cases;
mod quiet_window;
mod settings_live;
mod settings_panel;
mod settings_pieces;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_settings_panel::app::use_stats_accounts_app_provider;
use kangentic_ui_settings_panel::settings::accounts::account_login_dialog::AccountLoginDialog;
use kangentic_ui_settings_panel::settings::accounts::account_row_skeleton::AccountRowSkeleton;
use kangentic_ui_settings_panel::settings::lazy_settings_panel::SettingsPanel;
use serde_json::Value;

use accounts::{ListedRow, LoginCase, PlainMeter, RowCase};
use cases::{case_index, case_of_address, named_cases, of_address};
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
            name: "accounts",
            show: Rows,
        },
        Page {
            name: "login",
            show: Login,
        },
    ];
    rsx! {
        Pages { pages }
    }
}

/// The names of the pieces, in the order of their recording. The dialog covers the page, so it is shown alone.
fn piece_names() -> Vec<String> {
    if let Some(alone) = of_address("piece") {
        return vec![alone];
    }
    let recording =
        serde_json::from_str::<Value>(include_str!("../../fixtures/settings-pieces.json"));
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
        if let Some(shown) =
            case_of_address::<PanelCase>(include_str!("../../fixtures/settings-panel.json"))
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
        let cases =
            named_cases::<LoginCase>(include_str!("../../fixtures/account-login-dialog.json"));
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
