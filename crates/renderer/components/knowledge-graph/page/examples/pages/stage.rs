//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_shared_types::{
    KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress, KnowledgeGraphProjection,
};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::page;
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_knowledge_graph::app::use_knowledge_graph_app_provider;
use kangentic_ui_knowledge_graph::knowledge_graph_body::KnowledgeGraphBody;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::KnowledgeGraphCanvas;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::use_knowledge_graph_scene::CameraMemory;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_window_manager::RevealTask;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::cases::{ShownChat, ShownControls, ShownDetail, ShownPicker};
use crate::look::MapLook;
use crate::outside::Example;
use crate::quiet_app::{QuietApp, Talk};
use crate::whole_page::ShownPage;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    #[serde(default)]
    props: Value,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    answers: Option<Value>,
    width: Option<f64>,
}

#[derive(Clone, PartialEq)]
struct Shown {
    walk: Walk,
    quiet: QuietApp,
    turn: usize,
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// What a step changed of the properties.
static CHANGED: GlobalSignal<Value> = Signal::global(|| json!({}));
/// What this walk's app asked, and what its components told.
static TALK: GlobalSignal<Rc<Talk>> = Signal::global(Rc::default);

fn tell(name: &str, value: impl Into<Value>) {
    TALK.peek().note("told", json!([name, value.into()]));
}

fn read<T: DeserializeOwned>(what: &'static str, text: &str) -> Option<T> {
    serde_json::from_str(text)
        .inspect_err(|error| tracing::error!(%error, what, "it could not be read"))
        .ok()
}

/// What the rest of the app and main do in a step: `[name, ...given]`, by the names of the original's store and of
/// what main tells of itself.
fn do_all(quiet: &QuietApp, does: &Value) {
    let graph = &quiet.app.graph;
    for step in does.as_array().into_iter().flatten() {
        let (first, second) = (&step[1], &step[2]);
        let id = first.as_str().unwrap_or_default();
        match step[0].as_str().unwrap_or_default() {
            "open" => graph.open(first.as_str()),
            "close" => graph.close(),
            "askInGraph" => graph.ask_in_graph(id, second.as_str()),
            "configChanged" => graph.apply_config_changed(),
            "graphChanged" => graph.apply_graph_changed(id),
            "graphBuildProgress" => {
                if let Some(progress) =
                    read::<KnowledgeGraphBuildProgress>("a progress", &second.to_string())
                {
                    graph.apply_build_progress(id, progress);
                }
            }
            "answerStream" => {
                if let Some(event) =
                    read::<KnowledgeGraphAnswerStreamPush>("a push", &first.to_string())
                {
                    graph.apply_answer_stream(event);
                }
            }
            other => tracing::error!(other, "nothing does this"),
        }
    }
}

/// Notes what the stores say of the board, of the settings and of the graph's windows, for as long as the page is there.
fn hear_stores(quiet: &QuietApp, talk: &Rc<Talk>) {
    let app = &quiet.app;
    let changes = |mut known: Vec<Value>| {
        let talk = Rc::clone(talk);
        move |names: &[&str], now: Vec<Value>| {
            for ((name, now), known) in names.iter().zip(now).zip(&mut known) {
                if *known != now {
                    talk.note("told", json!([name, now]));
                    *known = now;
                }
            }
        }
    };
    let nothing = || vec![Value::Null, Value::Null];
    let sessions = std::cell::RefCell::new(changes(nothing()));
    std::mem::forget(app.sessions.store().subscribe(move |state, _| {
        let now = vec![
            json!(state.detail_task_id),
            json!(state.pending_open_task_id),
        ];
        sessions.borrow_mut()(&["detailTaskId", "pendingOpenTaskId"], now);
    }));
    let configs = std::cell::RefCell::new(changes(vec![json!(false), Value::Null]));
    std::mem::forget(app.configs.store().subscribe(move |state, _| {
        let now = vec![json!(state.settings_open), json!(state.last_settings_tab)];
        configs.borrow_mut()(&["settingsOpen", "lastSettingsTab"], now);
    }));
    let windows = std::cell::RefCell::new(changes(vec![json!([])]));
    std::mem::forget(app.windows.store().subscribe(move |state, _| {
        let open = state.order.iter().filter_map(|id| state.window(id));
        let open = open
            .map(|window| json!([window.anchor, window.project_id, window.scroll_to_turn_uuid]));
        windows.borrow_mut()(&["windows"], vec![open.collect()]);
    }));
}

fn show(walk: Option<Walk>) {
    *CHANGED.write() = json!({});
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    let shown = walk.map(|walk| {
        let talk = Rc::new(Talk::default());
        talk.answers(walk.answers.as_ref().unwrap_or(&json!({})));
        *TALK.write() = Rc::clone(&talk);
        let quiet = QuietApp::new(
            &json!({ "computer": walk.state["computer"] }),
            Rc::clone(&talk),
        );
        for id in quiet.app.windows.get().windows.keys() {
            quiet.app.windows.close_window(id);
        }
        // Its session has the first name, as the original's has.
        quiet.app.graph.end_chat();
        quiet.fill(&walk.state);
        hear_stores(&quiet, &talk);
        talk.heard();
        do_all(&quiet, &walk.state["does"]);
        Shown { walk, quiet, turn }
    });
    *SHOWN.write() = shown;
}

/// `known` with what `more` says of the same names.
fn with(known: &Value, more: &Value) -> Value {
    let mut all = known.as_object().cloned().unwrap_or_default();
    all.extend(more.as_object().cloned().unwrap_or_default());
    Value::Object(all)
}

/// Puts the stage where the walks find it: `window.stage`.
fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: fn(&str)| {
        let screens = screens.clone();
        let does = Closure::<dyn FnMut(String)>::new(move |text: String| {
            let _screens = screens.enter();
            does(&text);
        });
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does.into_js_value());
    };
    offer("show", |text| {
        if let Some(walk) = read("a walk", text) {
            show(walk);
        }
    });
    offer("set", |text| {
        if let Some(state) = read::<Value>("a state", text) {
            if let Some(shown) = &*SHOWN.peek() {
                shown.quiet.fill(&state);
                do_all(&shown.quiet, &state["does"]);
            }
            let changed = with(&CHANGED.peek(), &state);
            *CHANGED.write() = changed;
        }
    });
    offer("answers", |text| {
        if let Some(more) = read::<Value>("answers", text) {
            TALK.peek().answers(&more);
        }
    });
    let hears = screens.clone();
    let hear = move || {
        let _screens = hears.enter();
        json!({ "asked": TALK.peek().heard() }).to_string()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    let _ = Reflect::set(&object, &"heard".into(), &hear);
    if let Some(window) = page::window() {
        let _ = Reflect::set(&window, &"stage".into(), &object);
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
                    style: "position:relative;width:{shown.walk.width.unwrap_or(400.0)}px",
                    OneWalk { walk: shown.walk.clone(), quiet: shown.quiet.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(walk: Walk, quiet: QuietApp) -> Element {
    use_outside_provider(|| Rc::new(Example::default()));
    use_core_provider(|| quiet.core.clone());
    use_knowledge_graph_app_provider(|| quiet.app.clone());
    let props = with(&walk.props, &CHANGED());
    let ontell = use_callback(|(name, value): (&'static str, Value)| tell(name, value));
    let names =
        |name: &str| serde_json::from_value::<Vec<String>>(props[name].clone()).unwrap_or_default();
    let height = props["height"].as_f64().unwrap_or(700.0);
    match walk.draw.as_str() {
        "canvas" => rsx! {
            ShownCanvas { walked: props }
        },
        "controls" => rsx! {
            div { style: "height:620px",
                ShownControls { given: props["given"].clone(), ontell }
            }
        },
        "detail" => rsx! {
            ShownDetail { given: props["given"].clone(), has: names("has"), ontell }
        },
        "picker" => rsx! {
            ShownPicker {
                projects: props["projects"].clone(),
                open_project_id: props["openProjectId"].clone(),
                selected_ids: names("selectedIds"),
                pending_ids: names("pendingIds"),
                ontell,
            }
        },
        "chat" => rsx! {
            div { style: "height:600px",
                ShownChat {
                    thread: props["thread"].clone(),
                    closed: names("closed"),
                    asks: props["asks"] != json!(false),
                    ontell,
                }
            }
        },
        "body" => rsx! {
            div { style: "display:flex;flex-direction:column;height:{height}px",
                ShownBody { has: names("has"), ontell }
            }
        },
        "page" => rsx! {
            ShownPage { quiet }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}

/// `has` names what the window around the graph offers: `choose`, `reveal` and `settings`.
#[component]
fn ShownBody(has: Vec<String>, ontell: EventHandler<(&'static str, Value)>) -> Element {
    let has = |name: &str| has.iter().any(|has| has == name);
    let tells = |name: &'static str| {
        let tell = move |()| ontell.call((name, Value::Null));
        has(name).then(|| EventHandler::new(tell))
    };
    let reveal =
        move |task: RevealTask| ontell.call(("reveal", json!([task.task_id, task.project_id])));
    rsx! {
        KnowledgeGraphBody {
            onchooseansweragent: tells("choose"),
            onrevealtask: has("reveal").then(|| EventHandler::new(reveal)),
            onopensettings: tells("settings"),
        }
    }
}

#[component]
fn ShownCanvas(walked: Value) -> Element {
    let props = walked;
    // A map stays the same one until a step gives another.
    let maps = props["projection"].clone();
    let map = use_memo(use_reactive!(|maps| {
        let map = serde_json::from_value::<KnowledgeGraphProjection>(maps);
        map.map(Shared::new)
            .inspect_err(|error| tracing::error!(%error, "a map could not be read"))
            .ok()
    }));
    let looks = props.clone();
    let look = use_memo(use_reactive!(|looks| {
        let look = serde_json::from_value::<MapLook>(looks).unwrap_or_default();
        Kept::of(&look)
    }));
    let mut selected = use_signal(|| None::<usize>);
    let given = props["selectedIndex"]
        .as_u64()
        .and_then(|index| usize::try_from(index).ok());
    use_effect(use_reactive!(|given| selected.set(given)));
    let memory = use_hook(CameraMemory::default);
    let height = props["height"].as_f64().unwrap_or(600.0);
    let width = props["width"]
        .as_f64()
        .map_or("auto".to_owned(), |width| format!("{width}px"));
    let Some(projection) = map() else {
        return rsx! {};
    };
    let Kept(look) = look();
    rsx! {
        div { style: "position:relative;height:{height}px;width:{width}",
            if props["isGone"] != json!(true) {
                KnowledgeGraphCanvas {
                    projection,
                    highlighted: look.highlighted.clone(),
                    selected_index: selected(),
                    onselect: move |index: Option<usize>| {
                        tell("select", json!(index));
                        selected.set(index);
                    },
                    reset_keeps_selection: look.plain.reset_keeps_selection,
                    onactivate: move |index: usize| tell("activate", json!(index)),
                    show_edges: look.plain.show_edges,
                    show_labels: look.plain.show_labels,
                    show_titles: look.plain.show_titles,
                    color_mode: look.plain.color_mode(),
                    granularity: look.plain.granularity,
                    chrome_insets: look.plain.chrome_insets.map(Into::into).unwrap_or_default(),
                    framing_indices: look.framing_indices.clone(),
                    strengths: look.strengths.clone(),
                    ringed: look.ringed.clone(),
                    focus_indices: look.focus_indices.clone(),
                    islands: look.islands.clone(),
                    world_extent: look.plain.world_extent,
                    camera_memory: memory.clone(),
                    camera_memory_key: look.plain.camera_memory_key.clone(),
                }
            }
        }
    }
}

/// The lists of a look, each one the same until a step changes something.
struct Lists {
    plain: MapLook,
    highlighted: Option<Shared<indexmap::IndexSet<usize>>>,
    framing_indices: Option<Shared<Vec<usize>>>,
    strengths: Option<Shared<std::collections::HashMap<usize, f64>>>,
    ringed: Option<Shared<std::collections::HashSet<usize>>>,
    focus_indices: Option<Shared<Vec<usize>>>,
    islands: Option<
        Shared<Vec<kangentic_ui_knowledge_graph::knowledge_graph_canvas::compose_islands::Island>>,
    >,
}

#[derive(Clone)]
struct Kept(Rc<Lists>);

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Kept {
    fn of(look: &MapLook) -> Self {
        Self(Rc::new(Lists {
            highlighted: look.highlighted.clone().map(Shared::new),
            framing_indices: look.framing_indices.clone().map(Shared::new),
            strengths: look.strengths().map(Shared::new),
            ringed: look.ringed.clone().map(Shared::new),
            focus_indices: look.focus_indices.clone().map(Shared::new),
            islands: look.islands.clone().map(Shared::new),
            plain: look.clone(),
        }))
    }
}
