//! What `scripts/port-walk.ts` plays on: the stage of `../original/main.tsx`, made of the port's windows.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use js_sys::{Object, Reflect};
use kangentic_ui_common::page;
use kangentic_ui_stores::{Shared, rows};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_window_manager::OpenWindow;
use kangentic_ui_window_manager::components::WindowLayer;
use kangentic_ui_window_manager::store::window_store::WindowManagers;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::closure::Closure;

use crate::changes::change;
use crate::example_app::{Answers, ExampleApp, use_app};
use crate::stage::read;

/// Gives a stand-in a box. `../original/index.html` has the same.
const STAND_INS: &str =
    "other-part { display: block; min-width: 40px; min-height: 20px; flex: 1 1 0; }";

/// What a walk changes, by name, each with a list of what it is given.
type State = IndexMap<String, Vec<Value>>;

#[derive(Deserialize)]
struct Walk {
    #[serde(default)]
    state: State,
    #[serde(default)]
    answers: Answers,
}

#[derive(Clone)]
struct Shown {
    app: ExampleApp,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// `useConfigStore.setState` with some members of the config changed.
fn change_config(app: &ExampleApp, change: &Value) {
    app.windows.configs.set(|state| {
        let mut config = json!(*state.config);
        for (name, value) in change.as_object().unwrap() {
            config[name] = value.clone();
        }
        state.config = Shared::new(read(&config));
    });
}

fn fill(app: &ExampleApp, state: State) {
    let (board, layer) = (&app.windows.board, &app.windows.layers.board);
    for (name, values) in state {
        match name.as_str() {
            "tasks" => {
                let tasks = values.iter().map(|task| Shared::new(read(task))).collect();
                board.set(|state| state.tasks = Shared::new(tasks));
            }
            "archived" => {
                let tasks = values.iter().map(|task| Shared::new(read(task))).collect();
                board.set(|state| state.archived_tasks = Shared::new(tasks));
            }
            "lanes" => {
                let lanes = values.iter().map(read).collect::<Vec<_>>();
                board.set(|state| state.swimlanes = rows(lanes).into());
            }
            "view" => {
                board.set(|state| state.active_view = read(&values[0]));
            }
            "config" => change_config(app, &values[0]),
            "windows" => {
                for anchor in values.iter().filter_map(Value::as_str) {
                    layer.open_window(OpenWindow {
                        anchor: anchor.to_owned(),
                        title: anchor.to_owned(),
                        ..OpenWindow::default()
                    });
                }
            }
            "dock" => {
                let name = |at: usize| values[at].as_str().unwrap();
                layer.dock_into_window(name(0), name(1), read(&values[2]));
            }
            "detail" => app.windows.host.set_detail_task_id(values[0].as_str()),
            "field" => {
                let field = append("input", "[data-testid='task-detail-dialog']");
                field.set_attribute("data-testid", "field").unwrap();
            }
            // The field of a terminal that the keyboard goes to.
            "keyboard" => {
                let field = append("textarea", "[data-testid='TerminalTab']");
                field.set_class_name("xterm-helper-textarea");
            }
            other => assert!(change(&app.stage, other, &values), "there is no {other}"),
        }
    }
}

/// Puts an element of that kind at the end of another.
fn append(kind: &str, into: &str) -> web_sys::Element {
    let document = page::document().unwrap();
    let made = document.create_element(kind).unwrap();
    let into = document.query_selector(into).unwrap();
    into.unwrap().append_child(&made).unwrap();
    made
}

fn show(walk: Option<Walk>, screens: &Screens) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    let app = ExampleApp::new(screens.clone(), WindowManagers::default(), walk.answers);
    let scene = Rc::clone(&app.stage.scene);
    app.stage
        .fake
        .elsewhere
        .note
        .replace(Some(Rc::new(move |line| {
            if line != json!(["terminals resize"]) {
                scene.note(line);
            }
        })));
    app.stage.scene.listen_to_reports();
    fill(&app, walk.state);
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown { app, turn });
}

/// Calls right after each other in one order: effects of a parent ask after its children in React, and before in Dioxus.
fn in_one_order(lines: &[Value]) -> Vec<String> {
    let lines = lines
        .iter()
        .map(|line| (line[0] == "call", line.to_string()));
    let mut lines: Vec<(bool, String)> = lines.collect();
    for calls in lines.chunk_by_mut(|left, right| left.0 && right.0) {
        calls.sort();
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

fn heard() -> String {
    let Some(Shown { app, .. }) = SHOWN.peek().clone() else {
        return json!({ "asked": [], "toasts": [], "windows": [] }).to_string();
    };
    let toasts = app.stage.fake.toasts.get();
    let toasts = toasts.toasts.iter();
    let toasts = toasts.map(|toast| json!([toast.variant, toast.title, toast.message]));
    let layer = app.windows.layers.board.get();
    let windows = layer.windows.values();
    let windows = windows.map(|window| json!([window.id, window.state, window.parked]));
    let asked = in_one_order(&app.stage.scene.take_lines());
    let (toasts, windows) = (toasts.collect::<Value>(), windows.collect::<Value>());
    json!({ "asked": asked, "toasts": toasts, "windows": windows }).to_string()
}

fn shown_app() -> ExampleApp {
    SHOWN.peek().as_ref().unwrap().app.clone()
}

/// Puts the stage where `port-walk.ts` finds it: `window.stage`.
fn offer() {
    let (object, screens) = (Object::new(), Screens::here());
    let offer = |name: &str, does: fn(&str, &Screens)| {
        let screens = screens.clone();
        let does = Closure::<dyn FnMut(String)>::new(move |text: String| {
            let _screens = screens.enter();
            does(&text, &screens);
        });
        Reflect::set(&object, &name.into(), &does.into_js_value()).unwrap();
    };
    offer("show", |text, screens| {
        show(serde_json::from_str(text).unwrap(), screens);
    });
    offer("set", |text, _| {
        fill(&shown_app(), serde_json::from_str(text).unwrap());
    });
    offer("answers", |text, _| {
        let more: Answers = serde_json::from_str(text).unwrap();
        shown_app().answers.borrow_mut().extend(more);
    });
    let hears = screens.clone();
    let hear = Closure::<dyn FnMut() -> String>::new(move || {
        let _screens = hears.enter();
        heard()
    });
    Reflect::set(&object, &"heard".into(), &hear.into_js_value()).unwrap();
    Reflect::set(&page::window().unwrap(), &"stage".into(), &object).unwrap();
}

/// Puts the look the address asks for on the page.
fn set_theme() {
    let window = web_sys::window().unwrap();
    if window.location().search().unwrap().contains("theme=light") {
        let root = window.document().unwrap().document_element().unwrap();
        root.class_list().add_1("theme-light").unwrap();
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(set_theme);
    use_hook(offer);
    rsx! {
        style { {STAND_INS} }
        div {
            "data-testid": "board",
            "data-dismiss-layer": "board",
            class: "fixed inset-0 left-16",
            button { r#type: "button", "A card" }
        }
        // The layer draws in here when it is there. It has the id of the one it would make.
        div { id: "window-layer-root", "data-walk": "true" }
        for shown in SHOWN() {
            OneWalk { key: "{shown.turn}", shown }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    use_app(&shown.app);
    rsx! {
        WindowLayer {}
    }
}
