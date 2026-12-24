//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_shared_types::{Session, WorkflowDetail};
use kangentic_ui_common::page;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::set_sessions;
use kangentic_ui_workflows::app::WorkflowsApp;
use kangentic_ui_workflows::workflow_canvas::{MoveCards, WorkflowCanvas};
use kangentic_ui_workflows::workflow_layout::Point;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::main_process::{Answers, MainProcess};
use crate::app::{board_state, read, use_app_with};
use crate::parts::Part;
use crate::walk_app::{fill_updater, fill_workflows, fill_workflows_page, use_walk_app};

/// `NOW` of the board's scenarios: noon in UTC on the second of January 2026.
const NOW: f64 = 1_767_355_200_000.0;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    #[serde(default)]
    props: Value,
    width: Option<f64>,
    #[serde(default)]
    state: Value,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    main: Rc<MainProcess>,
    /// Set when the walk is drawn.
    app: Rc<RefCell<Option<WorkflowsApp>>>,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// What the walk's component is given now.
pub static PROPS: GlobalSignal<Value> = Signal::global(|| Value::Null);
/// The workflow in `PROPS`. The same one until a walk sets another.
pub static DETAIL: GlobalSignal<Option<Shared<WorkflowDetail>>> = Signal::global(|| None);

fn show(text: &str) {
    let walk: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if walk.is_null() {
        SHOWN.write().take();
        return;
    }
    let answers: Answers = walk.get("answers").map(read).unwrap_or_default();
    let walk: Walk = read(&walk);
    let main = Rc::new(MainProcess::default());
    main.answers.replace(Some(answers));
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *PROPS.write() = json!({});
    *DETAIL.write() = None;
    change_props(&walk.props);
    *SHOWN.write() = Some(Shown {
        walk,
        main,
        app: Rc::default(),
        turn,
    });
}

pub fn change_props(more: &Value) {
    if let Some(detail) = more.get("detail") {
        *DETAIL.write() = read::<Option<WorkflowDetail>>(detail).map(Shared::new);
    }
    let mut props = PROPS.write();
    for (name, value) in more.as_object().into_iter().flatten() {
        props[name.as_str()] = value.clone();
    }
}

/// The app of the walk that shows.
fn shown_app() -> Option<(Rc<MainProcess>, WorkflowsApp)> {
    let shown = SHOWN.peek().clone()?;
    let app = shown.app.borrow().clone()?;
    Some((shown.main, app))
}

fn set(state: &Value) {
    let Some((_, app)) = shown_app() else {
        return;
    };
    let page = &app.board;
    if let Some(fields) = state.get("board") {
        page.board
            .store()
            .set(|board| *board = board_state(board.clone(), fields));
    }
    if let Some(fields) = state.get("session") {
        page.sessions.store().set(|state| {
            if let Some(sessions) = fields.get("sessions") {
                set_sessions(state, read::<Vec<Shared<Session>>>(sessions));
            }
            if let Some(activity) = fields.get("sessionActivity") {
                state.session_activity = read(activity);
            }
            if let Some(reasons) = fields.get("sessionActivityReason") {
                state.session_activity_reason = read(reasons);
            }
        });
    }
    if let Some(fields) = state.get("flows") {
        page.workflows.set(|state| fill_workflows(state, fields));
    }
    if let Some(fields) = state.get("flowsPage") {
        page.workflows_page
            .set(|state| fill_workflows_page(state, fields));
    }
    if let Some(fields) = state.get("updater") {
        app.updater.set(|state| fill_updater(state, fields));
    }
    if let Some(props) = state.get("props") {
        change_props(props);
    }
}

fn heard() -> String {
    let Some((main, app)) = shown_app() else {
        return json!({ "asked": [], "toasts": [] }).to_string();
    };
    let page = &app.board;
    let toasts = page.toasts.get();
    let toasts = toasts.toasts.iter();
    let toasts = toasts.map(|toast| json!([toast.variant, toast.title, toast.message]));
    let (flows, flows_page) = (page.workflows.get(), page.workflows_page.get());
    let settings = page.configs.get();
    json!({
        "asked": main.asked.take(),
        "toasts": toasts.collect::<Vec<_>>(),
        "page": [json!(flows_page.page_open), json!(flows_page.view), json!(flows_page.origin)],
        "picked": [&flows.selected_workflow_id, &flows.selected_task_key],
        "settings": [json!(settings.settings_open), json!(settings.project_settings_initial_tab)],
    })
    .to_string()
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
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer("show", show);
    offer("answers", |text| {
        let more: Answers = serde_json::from_str(text).unwrap_or_default();
        if let Some((main, _)) = shown_app() {
            main.answers.borrow_mut().get_or_insert_default().extend(more);
        }
    });
    offer("set", |text| {
        set(&serde_json::from_str(text).unwrap_or(Value::Null));
    });
    let hears = screens.clone();
    let hear = move || {
        let _screens = hears.enter();
        heard()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    let _ = Reflect::set(&object, &"heard".into(), &hear);
    if let Some(window) = page::window() {
        let _ = Reflect::set(window.unchecked_ref(), &"stage".into(), &object);
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(offer);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            for shown in shown {
                div {
                    key: "{shown.turn}",
                    width: "{shown.walk.width.unwrap_or(400.0)}px",
                    margin: "24px",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown {
        walk,
        main,
        app: kept,
        ..
    } = shown;
    let time = LocalTime::at(NOW);
    let page = use_app_with(&walk.state, Some(time), &main);
    let app = use_walk_app(&page, &walk.state, &main);
    use_hook(|| kept.replace(Some(app)));
    let told = use_callback(move |what: Value| main.tell("told", what));
    match walk.draw.as_str() {
        "WorkflowCanvas" => rsx! {
            Canvas { told }
        },
        other => rsx! {
            Part { draw: other, told }
        },
    }
}

/// The page around the canvas: it keeps the selection, as `WorkflowsView` does.
#[component]
fn Canvas(told: Callback<Value>) -> Element {
    let props = PROPS();
    let visible_keys = use_memo(|| PROPS.read()["visibleKeys"].clone());
    let visible_keys = use_memo(move || {
        let keys = visible_keys.read();
        let keys: Option<HashSet<String>> = read(&keys);
        keys.map(Rc::new)
    });
    let on_move_cards = use_hook(|| {
        MoveCards::new(move |positions, target| {
            let target = json!({ "homeProjectId": target.home_project_id, "workflowId": target.workflow_id });
            told.call(json!(["move", positions, target]));
        })
    });
    let Some(detail) = DETAIL() else {
        return VNode::empty();
    };
    let text = |name: &str| props[name].as_str().map(str::to_owned);
    rsx! {
        div { height: "{props[\"height\"].as_f64().unwrap_or(520.0)}px",
            WorkflowCanvas {
                detail,
                selected_task_key: text("selectedTaskKey"),
                editable: props["editable"] != json!(false),
                plan_held: props["planHeld"] == json!(true),
                on_select_task: move |key: Option<String>| {
                    told.call(json!(["select", key]));
                    change_props(&json!({ "selectedTaskKey": key }));
                },
                on_open_task: move |key: String| told.call(json!(["open", key])),
                on_move_cards,
                on_link: move |(blocker, blocked): (String, String)| told.call(json!(["link", blocker, blocked])),
                visible_keys: visible_keys(),
                add_task_refusal: text("addTaskRefusal"),
                on_add_task: move |()| told.call(json!(["add"])),
                on_auto_layout: move |()| told.call(json!(["auto-layout"])),
                on_card_context_menu: move |(key, place): (String, Point)| {
                    told.call(json!(["menu", key, place.x.round(), place.y.round()]));
                },
                done_column_color: "#10b981",
            }
        }
    }
}
