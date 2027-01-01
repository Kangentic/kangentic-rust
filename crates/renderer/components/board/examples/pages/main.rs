//! The board with its toolbar, filled with what the original's web demo has in its scene of the same name.
//!
//! It sits where the demo has it, and the time stands still at the moment the data was read. `&theme=light` shows
//! the light look, and `&state=` takes the settings and the cards that the demo takes under that name. What other
//! crates draw is a plain button with a name, and nothing here reaches an app. The page `walks` is the stage that
//! `scripts/port-walk.ts` plays on.

mod app;
mod run_order;
mod stage;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_types::Project;
use kangentic_ui_board::activity::activity_debug_overlay::ActivityDebugOverlay;
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_board::toolbar::host_degraded_strip::HostDegradedStrip;
use kangentic_ui_board::toolbar::view_toggle::ViewToggle;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::screen::{BOARD, Screens, use_shown};
use serde_json::Value;

use app::use_app;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(all);
}

fn all() -> Element {
    let pages = vec![
        Page {
            name: "board",
            show: Plain,
        },
        Page {
            name: "session-states",
            show: SessionStates,
        },
        Page {
            name: "board-workflow",
            show: BoardWorkflow,
        },
        Page {
            name: "run-order",
            show: RunOrder,
        },
        Page {
            name: "activity-overlay",
            show: ActivityOverlay,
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

/// Whether the page has its look. The toolbar and the columns measure themselves when they are first drawn, and in
/// the original the styles are there before that.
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

/// Changes the data as the demo's `state=` does: base64url of JSON with `config` and `tasks`, each task with its
/// `id` and the fields to replace.
fn patch(data: &mut Value) {
    let state = from_address("state").and_then(|state| {
        let text = state.replace('-', "+").replace('_', "/");
        web_sys::window()?.atob(&text).ok()
    });
    let Some(state) = state else {
        return;
    };
    let state: Value = serde_json::from_str(&state).unwrap_or(Value::Null);
    let assign = |to: &mut Value, from: &Value| {
        for (key, value) in from.as_object().into_iter().flatten() {
            to[key.as_str()] = value.clone();
        }
    };
    assign(&mut data["config"]["config"], &state["config"]);
    for task in data["board"]["tasks"].as_array_mut().into_iter().flatten() {
        let patches = state["tasks"].as_array().into_iter().flatten();
        let id = task["id"].clone();
        for change in patches.filter(|change| change["id"] == id) {
            assign(task, change);
        }
    }
}

#[component]
fn Plain() -> Element {
    rsx! { Scene { data: include_str!("board.json") } }
}

#[component]
fn SessionStates() -> Element {
    rsx! { Scene { data: include_str!("session-states.json") } }
}

#[component]
fn BoardWorkflow() -> Element {
    rsx! { Scene { data: include_str!("board-workflow.json") } }
}

#[component]
fn RunOrder() -> Element {
    rsx! { Scene { data: include_str!("board.json"), is_run_order: true } }
}

#[component]
fn ActivityOverlay() -> Element {
    rsx! { Scene { data: include_str!("activity-overlay.json") } }
}

#[component]
fn Scene(data: &'static str, #[props(default)] is_run_order: bool) -> Element {
    let has_look = use_look();
    rsx! {
        if has_look {
            Filled { data, is_run_order }
        }
    }
}

#[component]
fn Filled(data: &'static str, is_run_order: bool) -> Element {
    let data: Value = use_hook(|| {
        let mut data = app::read(&serde_json::from_str(data).unwrap_or(Value::Null));
        if is_run_order {
            run_order::fill(&mut data);
        }
        patch(&mut data);
        data
    });
    let now = data["now"].as_f64().unwrap_or_default();
    let time = LocalTime {
        now,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    let page = use_app(&data, Some(time));
    let project: Option<Shared<Project>> =
        use_store(page.projects.store(), |state| state.current_project.clone());
    let active_view = use_shown(&BOARD, (), |state, ()| state.active_view);
    let mut is_terminal_open = use_signal(|| false);
    // The rail, the project panel, the title bar and the bottom panel of the demo's window have this room.
    rsx! {
        div { class: "fixed flex flex-col min-w-0", left: "344px", top: "40px", right: "0", height: "540px",
            ViewToggle {
                onlaunchprompt: |_| {},
                ontogglecommandterminal: move |()| is_terminal_open.toggle(),
                command_terminal_open: is_terminal_open(),
            }
            if let Some(project) = project {
                HostDegradedStrip { project }
            }
            if active_view != BoardView::Backlog {
                div { class: "flex-1 min-h-0 overflow-hidden", KanbanBoard {} }
            }
        }
        ActivityDebugOverlay {}
        if is_run_order {
            run_order::Pushes {}
        }
    }
}
