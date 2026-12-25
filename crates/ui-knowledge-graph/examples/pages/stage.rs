//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_shared_types::KnowledgeGraphProjection;
use kangentic_ui_common::page;
use kangentic_ui_knowledge_graph::app::use_knowledge_graph_app_provider;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::KnowledgeGraphCanvas;
use kangentic_ui_knowledge_graph::use_knowledge_graph_scene::CameraMemory;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::look::MapLook;
use crate::quiet_app::quiet_app;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    #[serde(default)]
    props: Value,
    width: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    walk: Walk,
    turn: usize,
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// What a step changed of the properties.
static CHANGED: GlobalSignal<Value> = Signal::global(|| json!({}));
static HEARD: GlobalSignal<Vec<Value>> = Signal::global(Vec::new);

fn tell(name: &str, value: impl Into<Value>) {
    HEARD.write().push(json!(["told", [name, value.into()]]));
}

fn read<T: DeserializeOwned>(what: &'static str, text: &str) -> Option<T> {
    serde_json::from_str(text)
        .inspect_err(|error| tracing::error!(%error, what, "it could not be read"))
        .ok()
}

fn show(walk: Option<Walk>) {
    HEARD.write().clear();
    *CHANGED.write() = json!({});
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = walk.map(|walk| Shown { walk, turn });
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
            let changed = with(&CHANGED.peek(), &state);
            *CHANGED.write() = changed;
        }
    });
    offer("answers", |_| {});
    let hears = screens.clone();
    let hear = move || {
        let _screens = hears.enter();
        let heard = std::mem::take(&mut *HEARD.write());
        json!({ "asked": heard }).to_string()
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
                    OneWalk { walk: shown.walk.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(walk: Walk) -> Element {
    use_knowledge_graph_app_provider(quiet_app);
    let props = with(&walk.props, &CHANGED());
    match walk.draw.as_str() {
        "canvas" => rsx! {
            ShownCanvas { walked: props }
        },
        other => rsx! {
            "There is no {other}"
        },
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
    let Some(projection) = map() else {
        return rsx! {};
    };
    let Kept(look) = look();
    rsx! {
        div { style: "position:relative;height:{height}px",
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
    islands: Option<Shared<Vec<kangentic_ui_knowledge_graph::compose_islands::Island>>>,
}

#[derive(Clone)]
struct Kept(std::rc::Rc<Lists>);

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Kept {
    fn of(look: &MapLook) -> Self {
        Self(std::rc::Rc::new(Lists {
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
