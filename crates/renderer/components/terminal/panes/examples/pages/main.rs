//! The terminals and the monitor by themselves, with made-up data. Nothing here reaches an app.
//!
//! `monitor` and `monitor-table` have what the original's web demo has in its scenes of those names. The time stands
//! still at the moment the data was read, or at `&now=` in milliseconds. `terminal` is a real terminal in its tab.
//! The page `walks` is the stage that `scripts/port-walk.ts` plays on. `&theme=light` shows the light look.

mod app;
mod stage;

use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_terminal::monitor::monitor_page::MonitorPage;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use app::draws::{Given, whole};
use app::use_terminals_app;

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(all);
}

fn all() -> Element {
    let pages = vec![
        Page {
            name: "monitor",
            show: MonitorCards,
        },
        Page {
            name: "monitor-table",
            show: MonitorList,
        },
        Page {
            name: "terminal",
            show: RealTerminal,
        },
        Page {
            name: "walks",
            show: stage::Walks,
        },
    ];
    use_hook(set_theme);
    rsx! {
        Pages { pages }
    }
}

fn from_address(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let mut pairs = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='));
    pairs
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
}

/// Puts the look the address asks for on the page.
fn set_theme() {
    let root = web_sys::window().and_then(|window| window.document()?.document_element());
    if let (Some(root), Some("light")) = (root, from_address("theme").as_deref()) {
        // Fails only for a class name with a space in it.
        let _ = root.class_list().add_1("theme-light");
    }
}

/// Whether the page has its look. The cards and the table measure themselves when they are first drawn, and in the
/// original the styles are there before that.
fn use_look() -> bool {
    let mut has_look = use_signal(is_styled);
    use_hook(|| {
        let window = web_sys::window();
        let Some(document) = window.and_then(|window| window.document()) else {
            return;
        };
        let screens = Screens::here();
        let on_load = Closure::<dyn FnMut()>::new(move || {
            let _here = screens.enter();
            if !*has_look.peek() && is_styled() {
                has_look.set(true);
            }
        });
        // Fails only for options that are not there. The event does not bubble, so this hears it on its way down.
        let _ = document.add_event_listener_with_callback_and_bool(
            "load",
            on_load.as_ref().unchecked_ref(),
            true,
        );
        // The page keeps its one listener as long as it lives.
        on_load.forget();
    });
    has_look()
}

/// `built.css` names its colors on the root.
fn is_styled() -> bool {
    let window = web_sys::window();
    let root = window
        .as_ref()
        .and_then(|window| window.document()?.document_element());
    let style = window
        .zip(root)
        .and_then(|(window, root)| window.get_computed_style(&root).ok()?);
    style.is_some_and(|style| {
        style
            .get_property_value("--color-surface")
            .is_ok_and(|color| !color.is_empty())
    })
}

#[component]
fn MonitorCards() -> Element {
    let has_look = use_look();
    rsx! {
        if has_look {
            MonitorScene { layout: "cards" }
        }
    }
}

#[component]
fn MonitorList() -> Element {
    let has_look = use_look();
    rsx! {
        if has_look {
            MonitorScene { layout: "table" }
        }
    }
}

#[component]
fn MonitorScene(layout: &'static str) -> Element {
    let (data, now) = use_hook(|| {
        let mut data: Value =
            serde_json::from_str(include_str!("monitor.json")).unwrap_or(Value::Null);
        let view = &mut data["config"]["config"]["monitor"];
        view["layout"] = json!(layout);
        let view = view.clone();
        data["monitor"]["view"] = view;
        let asked = from_address("now").and_then(|now| now.parse().ok());
        let now = asked.or_else(|| data["now"].as_f64()).unwrap_or_default();
        (data, now)
    });
    let time = LocalTime {
        now,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    let page = use_terminals_app(&data, Some(time), &Rc::default());
    let is_open = use_store(page.monitor().store(), |state| state.monitor_open);
    rsx! {
        div { id: "monitor-detail-layer-root" }
        if is_open {
            MonitorPage {}
        }
    }
}

/// The tab of a terminal, around a real one.
#[component]
fn RealTerminal() -> Element {
    let has_look = use_look();
    rsx! {
        if has_look {
            div { width: "900px", height: "420px", margin: "24px", RealTab {} }
        }
    }
}

#[component]
fn RealTab() -> Element {
    let data = use_hook(|| {
        let cases = include_str!("../../fixtures/draw-terminals.json");
        let cases: Value = serde_json::from_str(cases).unwrap_or(Value::Null);
        // A tab whose agent has shown.
        let mut data = cases["cases"][1]["input"][0].clone();
        data["terminal"] = json!({ "isReal": true });
        data
    });
    use_terminals_app(&data, None, &Rc::default());
    whole("TerminalTab", &Given(data["props"].clone()))
}
