//! The board with its toolbar, filled with what the original's web demo has in its scene of the same name.
//!
//! It sits where the demo has it, and the time stands still at the moment the data was read. `&theme=light` shows
//! the light look. What other crates draw is a plain button with a name, and nothing here reaches an app.

mod app;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_types::Project;
use kangentic_ui_board::activity_debug_overlay::ActivityDebugOverlay;
use kangentic_ui_board::host_degraded_strip::HostDegradedStrip;
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_board::view_toggle::ViewToggle;
use kangentic_ui_hooks::datetime::LocalTime;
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
            name: "activity-overlay",
            show: ActivityOverlay,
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

/// Puts the look the address asks for on the page.
fn set_theme() {
    let window = web_sys::window();
    let search = window.as_ref().and_then(|window| window.location().search().ok());
    let root = window.and_then(|window| window.document()?.document_element());
    if let (Some(root), true) = (root, search.is_some_and(|search| search.contains("theme=light"))) {
        // Fails only for a class name with a space in it.
        let _ = root.class_list().add_1("theme-light");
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
fn ActivityOverlay() -> Element {
    rsx! { Scene { data: include_str!("activity-overlay.json") } }
}

#[component]
fn Scene(data: &'static str) -> Element {
    let has_look = use_look();
    rsx! {
        if has_look {
            Filled { data }
        }
    }
}

#[component]
fn Filled(data: &'static str) -> Element {
    let data: Value = use_hook(|| app::read(&serde_json::from_str(data).unwrap_or(Value::Null)));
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
    }
}
