//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use js_sys::{Array, Object, Promise, Reflect};
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation, ipc};
use kangentic_ui_common::outside::{KeybindingOptions, LinkOpener, Outside, use_outside_provider};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::page;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_stores_board::Store;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::conversation;
use crate::layout::{Layout, ShownLayout};
use crate::outside::Example;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Given {
    /// Comes this many milliseconds after it was asked for.
    pub after: Option<i32>,
    #[serde(flatten)]
    pub says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Says {
    Ok { ok: Value },
    Error { error: String },
}

pub type Answers = HashMap<String, Given>;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    #[serde(default)]
    props: Map<String, Value>,
    width: Option<f64>,
    /// What the stores hold. A walk of what is around the board has one, and one of a conversation has none.
    state: Option<Value>,
    #[serde(default)]
    answers: Answers,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    main: Rc<Main>,
    layout: Option<Layout>,
    turn: usize,
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// What `window.electronAPI` calls a message, and its parameters in their order.
fn method(channel: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match channel {
        ipc::TRANSCRIPT_GET => ("transcripts.get", &["input"]),
        ipc::TRANSCRIPT_PAGE => ("transcripts.page", &["input"]),
        ipc::TRANSCRIPT_LOCATE => ("transcripts.locate", &["input"]),
        ipc::TRANSCRIPT_TIMELINE => ("transcripts.timeline", &["input"]),
        ipc::SESSION_GET_TASK_ROUTE => ("sessions.getTaskRoute", &["projectId", "taskId"]),
        ipc::SHELL_OPEN_EXTERNAL => ("shell.openExternal", &["url"]),
        ipc::WINDOW_MINIMIZE => ("window.minimize", &[]),
        ipc::WINDOW_MAXIMIZE => ("window.maximize", &[]),
        ipc::WINDOW_CLOSE => ("window.close", &[]),
        _ => return None,
    })
}

/// Main says only what a walk makes it say, and what it is asked is written down.
#[derive(Default)]
struct Main {
    heard: RefCell<Vec<Value>>,
    answers: RefCell<Answers>,
    reported: RefCell<HashSet<(&'static str, &'static str)>>,
}

/// By the page's own timer, which `port-walk.ts` runs.
pub async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

struct Link(Rc<Main>);

impl CoreLink for Link {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let Some((method, names)) = method(name) else {
            tracing::error!(name, "a message the stage does not know");
            return std::future::pending().boxed_local();
        };
        let given: Vec<Value> = names.iter().map(|name| params[name].clone()).collect();
        self.0.heard.borrow_mut().push(json!([method, given]));
        let Some(answer) = self.0.answers.borrow().get(method).cloned() else {
            return std::future::pending().boxed_local();
        };
        async move {
            if let Some(milliseconds) = answer.after {
                after(milliseconds).await;
            }
            match answer.says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(Failure::new("Error", error)),
            }
        }
        .boxed_local()
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// What a component on the stage tells of itself.
#[derive(Clone)]
pub struct Told(Rc<Main>);

impl PartialEq for Told {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Told {
    /// Is heard after the step.
    pub fn tell(&self, name: &str, value: &Value) {
        self.0
            .heard
            .borrow_mut()
            .push(json!(["told", [name, value]]));
    }

    /// Draws the component again with these in place of the same ones of the walk.
    pub fn change(&self, props: Value) {
        change(props);
    }
}

fn change(props: Value) {
    let Value::Object(props) = props else {
        return;
    };
    if let Some(shown) = &mut *SHOWN.write() {
        shown.walk.props.extend(props);
    }
}

/// A property of the original, or its default when the walk leaves it out.
pub fn given<T: DeserializeOwned + Default>(props: &Map<String, Value>, name: &str) -> T {
    let Some(value) = props.get(name) else {
        return T::default();
    };
    serde_json::from_value(value.clone()).unwrap_or_else(|error| {
        tracing::error!(%error, name, "a property could not be read");
        T::default()
    })
}

fn show(walk: Option<Walk>) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    let main = Main {
        answers: RefCell::new(walk.answers.clone()),
        ..Main::default()
    };
    let layout = walk.state.as_ref().map(|state| {
        let layout = Layout::new(&walk.props, state);
        layout.answer(&walk.answers);
        layout
    });
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk,
        main: Rc::new(main),
        layout,
        turn,
    });
}

fn shown_main() -> Option<Rc<Main>> {
    SHOWN.peek().as_ref().map(|shown| Rc::clone(&shown.main))
}

fn shown_layout() -> Option<Layout> {
    SHOWN.peek().as_ref().and_then(|shown| shown.layout.clone())
}

/// The keys in one order, because an object of the original has its own.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields
                .into_iter()
                .map(|(name, value)| (name, sorted(value)))
                .collect();
            fields.sort_by(|(one, _), (other, _)| one.cmp(other));
            Value::Object(fields.into_iter().collect())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(sorted).collect()),
        plain => plain,
    }
}

/// What was put in the clipboard: `walks.ts` keeps it.
fn written() -> Vec<String> {
    let written = page::window().and_then(|window| Reflect::get(&window, &"written".into()).ok());
    let Some(written) = written.filter(Array::is_array) else {
        return Vec::new();
    };
    let written = Array::from(&written.clone())
        .iter()
        .filter_map(|text| text.as_string())
        .collect();
    if let Some(window) = page::window()
        && let Ok(kept) = Reflect::get(&window, &"written".into())
    {
        // Fails only for an array that is frozen.
        let _ = Reflect::set(&kept, &"length".into(), &0.into());
    }
    written
}

fn heard() -> String {
    let mut asked = shown_main()
        .map(|main| main.heard.take())
        .unwrap_or_default();
    let written = written();
    let heard = if let Some(layout) = shown_layout() {
        asked.extend(layout.asked());
        json!({ "asked": asked, "written": written, "toasts": layout.shown_toasts(), "open": layout.pages_open() })
    } else {
        json!({ "asked": asked, "written": written, "toasts": [] })
    };
    sorted(heard).to_string()
}

/// Puts the stage where `port-walk.ts` finds it: `window.stage`.
fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: Box<dyn Fn(&str)>| {
        let screens = screens.clone();
        let does = move |text: String| {
            let _screens = screens.enter();
            does(&text);
        };
        let does = Closure::<dyn FnMut(String)>::new(does).into_js_value();
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer(
        "show",
        Box::new(|text| match serde_json::from_str(text) {
            Ok(walk) => show(walk),
            Err(error) => tracing::error!(%error, "a walk could not be read"),
        }),
    );
    offer(
        "set",
        Box::new(|text| {
            if let Ok(mut state) = serde_json::from_str::<Value>(text) {
                if let Some(layout) = shown_layout() {
                    layout.fill(&state["state"]);
                }
                change(state["props"].take());
            }
        }),
    );
    offer(
        "answers",
        Box::new(|text| {
            if let (Some(main), Ok(answers)) = (shown_main(), serde_json::from_str::<Answers>(text))
            {
                if let Some(layout) = shown_layout() {
                    layout.answer(&answers);
                }
                main.answers.borrow_mut().extend(answers);
            }
        }),
    );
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

/// What is around the components: that of `ui-common`'s own pages, with what this crate asks for.
struct Around {
    example: Example,
    main: Rc<Main>,
    layout: Option<Layout>,
}

impl Outside for Around {
    fn overlay_gate(&self) -> OverlayGate {
        self.example.overlay_gate()
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        self.example.use_keybinding(action_id, options, handle);
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        self.example.icon_catalog()
    }

    fn use_spinner_wait(&self) -> bool {
        self.example.use_spinner_wait()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.example.place_popover(trigger, popover, options)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        self.example.use_link_opener(task_id)
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        let layout = self.layout.as_ref();
        layout.map_or_else(|| self.example.agent_list(), Layout::agent_list)
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.layout.as_ref().and_then(Layout::automation_config)
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        _: &CaughtError,
    ) {
        // The app sends one of a kind in a run.
        if self.main.reported.borrow_mut().insert((area, operation)) {
            let heard = &self.main.heard;
            heard
                .borrow_mut()
                .push(json!(["report", [area, operation]]));
        }
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(offer);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            for Shown { walk, main, layout, turn } in shown {
                div {
                    key: "{turn}",
                    width: "{walk.width.unwrap_or(640.0)}px",
                    height: "{given::<Option<f64>>(&walk.props, \"height\").unwrap_or(480.0)}px",
                    margin: "24px",
                    display: "flex",
                    flex_direction: "column",
                    OneWalk { draw: walk.draw, props: walk.props.clone(), told: Told(main), layout }
                }
            }
        }
    }
}

#[component]
fn OneWalk(draw: String, props: Map<String, Value>, told: Told, layout: Option<Layout>) -> Element {
    use_outside_provider(|| {
        Rc::new(Around {
            example: Example::default(),
            main: Rc::clone(&told.0),
            layout: layout.clone(),
        })
    });
    use_core_provider(|| Core::new(Link(Rc::clone(&told.0))));
    use_context_provider(|| Shortcuts {
        config: Store::default(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    if let Some(layout) = layout {
        return rsx! {
            ShownLayout { layout, draw, walked: props }
        };
    }
    match draw.as_str() {
        "view" => rsx! {
            conversation::ShownView { walked: props, told }
        },
        "conversation" => rsx! {
            conversation::ShownConversation { walked: props, told }
        },
        "skeleton" => rsx! {
            conversation::ShownSkeleton { walked: props }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}
