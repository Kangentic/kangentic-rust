//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/walks.tsx`.

use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use js_sys::{Object, Reflect};
use kangentic_shared_types::{Session, SessionUsage};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_pop_out::app::use_pop_out_app_provider;
use kangentic_ui_settings_panel::app::{
    StatsAccountsApp, use_stats_accounts_app, use_stats_accounts_app_provider,
};
use kangentic_ui_settings_panel::settings::accounts::account_login_dialog::AccountLoginDialog;
use kangentic_ui_settings_panel::settings::shared::SettingTextInput;
use kangentic_ui_stats::stats_dashboard_body::StatsDashboardBody;
use kangentic_ui_stats::stats_page::StatsPage;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::accounts::{ListedRow, LoginCase, PlainMeter, RowCase};
use crate::cases::named_cases;
use crate::dashboard::DashboardCase;
use crate::quiet_window::{Answers, Given, Talk, quiet_app_with};
use crate::settings_live::{LiveSettings, PageOutside};
use crate::window_app;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    width: Option<f64>,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    answers: HashMap<String, Given>,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    app: StatsAccountsApp,
    talk: Rc<Talk>,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// The value of the field on the stage.
static VALUE: GlobalSignal<String> = Signal::global(String::new);
/// The account row on the stage, by the name of its recording.
static ROW: GlobalSignal<String> = Signal::global(String::new);
/// Whether the walk took its component away.
static IS_GONE: GlobalSignal<bool> = Signal::global(|| false);

/// What a walk says about one thing, or nothing when it leaves it as it is.
fn said<T: DeserializeOwned>(state: &Value, name: &str) -> Option<T> {
    let value = state.get(name)?.clone();
    match serde_json::from_value(value) {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::error!(%error, name, "the state of a walk could not be read");
            None
        }
    }
}

/// The page tells its components whether anybody sees it.
fn hide(is_hidden: bool) {
    let Some(document) = page::document() else {
        return;
    };
    let says = Object::new();
    // Each fails only for an object that takes no more properties.
    let _ = Reflect::set(&says, &"configurable".into(), &true.into());
    let _ = Reflect::set(&says, &"value".into(), &is_hidden.into());
    let _ = Reflect::define_property(&document, &"hidden".into(), &says);
}

fn fill(app: &StatsAccountsApp, state: &Value) {
    if let Some(shown) = said::<DashboardCase>(state, "dashboard") {
        shown.fill(app);
    }
    if let Some(sessions) = said::<Vec<Session>>(state, "sessions") {
        app.sessions.set(|state| {
            state.sessions = Shared::new(sessions.into_iter().map(Shared::from).collect());
        });
    }
    if let Some(usage) = said::<IndexMap<String, SessionUsage>>(state, "sessionUsage") {
        let usage = usage
            .into_iter()
            .map(|(id, usage)| (id, Shared::from(usage)));
        app.sessions
            .set(|state| state.session_usage = Shared::new(usage.collect()));
    }
    if let Some(is_hidden) = said(state, "hidden") {
        hide(is_hidden);
    }
    if let Some(value) = said(state, "value") {
        *VALUE.write() = value;
    }
    if let Some(row) = said(state, "row") {
        *ROW.write() = row;
    }
    if let Some(name) = said::<String>(state, "login") {
        let cases = named_cases::<LoginCase>(include_str!(
            "../../../settings/panel/fixtures/account-login-dialog.json"
        ));
        let named = cases.into_iter().find(|(case, _)| *case == name);
        if let Some((_, shown)) = named {
            shown.fill(app);
        }
    }
    if let Some(is_open) = said(state, "settingsOpen") {
        app.configs.set(|state| state.settings_open = is_open);
    }
    if let Some(is_visible) = said(state, "statusBarVisible") {
        app.configs.set(|state| {
            let mut config = (*state.config).clone();
            config.status_bar_visible = is_visible;
            state.config = config.into();
        });
    }
    if let Some(is_gone) = said(state, "gone") {
        *IS_GONE.write() = is_gone;
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a time in whole milliseconds"
)]
fn now() -> i64 {
    js_sys::Date::now() as i64
}

fn show(walk: Option<Walk>) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    let talk = Rc::new(Talk::default());
    talk.says.borrow_mut().extend(walk.answers.clone());
    let answers = Answers {
        talk: Some(talk.clone()),
        now: Some(Rc::new(now)),
        ..Answers::default()
    };
    let app = quiet_app_with(answers, Rc::new(PlainMeter));
    hide(false);
    *IS_GONE.write() = false;
    fill(&app, &walk.state);
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk,
        app,
        talk,
        turn,
    });
}

fn shown_now() -> Option<Shown> {
    SHOWN.peek().clone()
}

/// What the controls of `settings_live.rs` saved since the last call.
fn saved() -> Option<String> {
    let root = page::document()?.document_element()?;
    let saved = root.get_attribute("data-saved")?;
    // Fails only for a name that is no attribute.
    let _ = root.remove_attribute("data-saved");
    Some(saved)
}

fn heard() -> String {
    let asked = shown_now().map(|shown| shown.talk.asked.take());
    let mut asked = asked.unwrap_or_default();
    asked.extend(saved().map(|saved| ("saved", json!([saved]))));
    json!({ "asked": asked }).to_string()
}

/// Puts the stage where `port-walk.ts` finds it: `window.stage`.
fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: fn(&str)| {
        let screens = screens.clone();
        let does = move |text: String| {
            let _screens = screens.enter();
            does(&text);
        };
        let does = Closure::<dyn FnMut(String)>::new(does).into_js_value();
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer("show", |text| match serde_json::from_str(text) {
        Ok(walk) => show(walk),
        Err(error) => tracing::error!(%error, "a walk could not be read"),
    });
    offer("set", |text| {
        if let (Some(shown), Ok(state)) = (shown_now(), serde_json::from_str(text)) {
            fill(&shown.app, &state);
        }
    });
    offer("answers", |text| {
        let answers = serde_json::from_str::<HashMap<String, Given>>(text);
        if let (Some(shown), Ok(answers)) = (shown_now(), answers) {
            shown.talk.says.borrow_mut().extend(answers);
        }
    });
    let hears = screens.clone();
    let hear = move || {
        let _screens = hears.enter();
        heard()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    let _ = Reflect::set(&object, &"heard".into(), &hear);
    if let Some(window) = page::window() {
        let _ = Reflect::set(&window, &"stage".into(), &object);
    }
}

/// The page of `examples/original/walks.html`.
#[component]
pub fn Walks() -> Element {
    use_hook(|| {
        offer();
        // The charts stand from the start. How they move is compared on the page of the charts.
        let root = page::document().and_then(|document| document.document_element());
        if let Some(root) = root {
            // Fails only for a name that is no class.
            let _ = root.class_list().add_1("no-motion");
        }
    });
    let shown = SHOWN().filter(|_| !IS_GONE());
    rsx! {
        main { "data-walk": "true",
            for shown in shown {
                div {
                    key: "{shown.turn}",
                    style: "width: {shown.walk.width.unwrap_or(400.0)}px; margin: 24px",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown {
        walk, app, talk, ..
    } = shown;
    use_outside_provider(|| Rc::new(PageOutside));
    use_stats_accounts_app_provider(|| app);
    match walk.draw.as_str() {
        "dashboard" => rsx! {
            div { class: "flex flex-col bg-surface", height: "800px", StatsDashboardBody {} }
        },
        "controls" => rsx! {
            LiveSettings {}
        },
        "row" => rsx! {
            Row { talk: Told(talk) }
        },
        "login" => rsx! {
            AccountLoginDialog {}
        },
        "usage" => rsx! {
            Usage {}
        },
        _ => rsx! {
            Field { talk: Told(talk) }
        },
    }
}

/// Where a component writes down what it was told.
#[derive(Clone)]
struct Told(Rc<Talk>);

impl PartialEq for Told {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Field(talk: Told) -> Element {
    // Saves into what it shows, as a tab of the settings does.
    let save = use_callback(move |next: String| {
        let told = ("told", json!(["save", next]));
        talk.0.asked.borrow_mut().push(told);
        // One that is going away has no value to draw.
        if !*IS_GONE.peek() {
            *VALUE.write() = next;
        }
    });
    rsx! {
        SettingTextInput {
            value: VALUE(),
            oncommit: save,
            test_id: "branch",
            aria_label: "Branch",
        }
    }
}

#[component]
fn Row(talk: Told) -> Element {
    let act = use_callback(move |what: &'static str| {
        talk.0
            .asked
            .borrow_mut()
            .push(("told", json!(["row", what])));
    });
    let rows = use_hook(|| {
        named_cases::<RowCase>(include_str!(
            "../../../settings/panel/fixtures/account-row.json"
        ))
    });
    let shown = rows.into_iter().find(|(name, _)| *name == ROW());
    rsx! {
        for (_ , shown) in shown {
            ListedRow { shown, onact: act }
        }
    }
}

#[component]
fn Usage() -> Element {
    let window = use_pop_out_app_provider(window_app::quiet_app);
    use_core_provider(|| window.core.clone());
    let app = use_stats_accounts_app();
    let is_open = use_store(app.dashboard.store(), |state| state.stats_open);
    rsx! {
        if is_open {
            StatsPage {}
        }
    }
}
