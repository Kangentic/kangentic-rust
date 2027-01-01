//! What `scripts/port-walk.ts` plays on, made of the port's Command Terminal: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_ui_command_bar::command_terminal_browser::command_terminal_browser_host::{
    CommandTerminalBrowserBridge, CommandTerminalBrowserHost,
};
use kangentic_ui_command_bar::layer::command_terminal_layer::{
    CommandTerminalHost, CommandTerminalLayer, reconcile_command_terminal_windows,
    use_close_command_window_on_removal,
};
use kangentic_ui_command_bar::use_command_terminal_control::{
    CommandTerminalControlMark, use_command_terminal_control,
};
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Event, EventTarget, HtmlElement, PointerEvent, PointerEventInit};

use crate::app::{App, use_app};
use crate::main_process::{Answers, MainProcess};
use crate::pop_outs::show_open;
use crate::shared::plain;
use crate::shared::world::{change, parts, push_of};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Walk {
    draw: String,
    #[serde(default)]
    state: Value,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    main: Rc<MainProcess>,
    /// Set when the walk is drawn.
    app: Rc<RefCell<Option<App>>>,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

pub fn show(text: &str) {
    let walk: Value = serde_json::from_str(text).unwrap();
    if walk.is_null() {
        SHOWN.write().take();
        return;
    }
    let answers = walk
        .get("answers")
        .cloned()
        .map(serde_json::from_value::<Answers>);
    let answers = answers.map(Result::unwrap).unwrap_or_default();
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk: serde_json::from_value(walk).unwrap(),
        main: Rc::new(MainProcess::new(answers)),
        app: Rc::default(),
        turn,
    });
}

/// The app of the walk that shows.
fn shown_app() -> Option<App> {
    SHOWN.peek().as_ref()?.app.borrow().clone()
}

/// The browser takes the pointer away from a drag, in one of two ways.
fn give(what: &str) {
    let window = page::window().unwrap();
    if what == "blur" {
        let window: &EventTarget = window.unchecked_ref();
        window.dispatch_event(&Event::new(what).unwrap()).unwrap();
        return;
    }
    let init = PointerEventInit::new();
    init.set_pointer_id(1);
    init.set_bubbles(true);
    let event = PointerEvent::new_with_event_init_dict(what, &init).unwrap();
    let body = page::document().unwrap().body().unwrap();
    body.dispatch_event(&event).unwrap();
}

/// What a walk changes: a `World`, the buttons a header has no room for, and what main says by itself. `reconciles` is
/// what the app does before it shows the panel again, and `gives` what the browser says in the middle of a drag.
fn fill(app: &App, state: &Value) {
    let mut world = state.as_object().cloned().unwrap_or_default();
    if let Some(hidden) = world.remove("hidePills") {
        app.overflow
            .replace(serde_json::from_value(hidden).unwrap());
    }
    let push = world.remove("push");
    let reconciles = world.remove("reconciles").is_some();
    let gives = world.remove("gives");
    change(&app.page, serde_json::from_value(world.into()).unwrap());
    show_open(&app.page);
    if reconciles {
        reconcile_command_terminal_windows(&app.page, true);
    }
    if let Some(Value::String(what)) = gives {
        // Later, as the listeners enter the screens by themselves.
        wasm_bindgen_futures::spawn_local(async move { give(&what) });
    }
    if let Some([method, values @ ..]) = push.as_ref().and_then(Value::as_array).map(Vec::as_slice)
    {
        let method = method.as_str().unwrap();
        let (channel, message) = push_of(method, values).unwrap();
        app.main.push(channel, &message);
    }
}

fn answer(more: &str) {
    if let Some(app) = shown_app() {
        let more: Answers = serde_json::from_str(more).unwrap();
        app.main.answers.borrow_mut().extend(more);
    }
}

/// The browsers of the terminals. They stand beside the walk, straight in the page's body.
fn browsers() -> Vec<Value> {
    let document = page::document().unwrap();
    let panes = document
        .query_selector_all("[data-testid=\"command-terminal-browser-pane\"]")
        .unwrap();
    let panes =
        (0..panes.length()).filter_map(|index| panes.item(index)?.dyn_into::<HtmlElement>().ok());
    let shown = panes.map(|pane| {
        let style = pane.style();
        let text = |name: &str| style.get_property_value(name).unwrap();
        let round = |side: &str| {
            let pixels: f64 = text(side).trim_end_matches("px").parse().unwrap();
            json!((pixels * 10.0).round() / 10.0)
        };
        let names = pane.get_attribute_names().into_iter();
        let names = names.filter_map(|name| name.as_string()).filter(|name| {
            let is_ours = name.starts_with("data-")
                || matches!(name.as_str(), "class" | "inert" | "aria-hidden");
            is_ours && name != "data-dioxus-id"
        });
        let attributes: BTreeMap<String, Option<String>> = names
            .map(|name| {
                let value = pane.get_attribute(&name);
                (name, value)
            })
            .collect();
        let part = pane.query_selector("other-part").unwrap();
        let host = pane.parent_element();
        json!([
            attributes,
            [round("left"), round("top"), round("width"), round("height")],
            text("opacity"),
            text("pointer-events"),
            part.and_then(|part| part.get_attribute("given")),
            [
                host.as_ref().map(|host| host.class_name()),
                host.and_then(|host| host.get_attribute("data-testid")),
            ],
        ])
    });
    shown.collect()
}

/// React and Dioxus run the effects of components beside each other in another order, so only a terminal's own
/// lines keep theirs.
fn sorted(mut lines: Vec<Value>) -> Vec<Value> {
    lines.sort_by_cached_key(|line| match (line[0].as_str(), line[1].as_str()) {
        (Some("terminal"), Some(id)) => format!("terminal {id}"),
        _ => line.to_string(),
    });
    lines
}

fn heard() -> String {
    let Some(app) = shown_app() else {
        return json!({}).to_string();
    };
    let toasts = app.page.toasts.get();
    let toasts = toasts.toasts.iter().map(|toast| {
        let action = toast.action.as_ref().map(|action| action.label.clone());
        json!([toast.variant, toast.title, toast.message, action])
    });
    let kept = parts(&app.page)
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value));
    json!({
        "asked": sorted(app.main.heard.take()),
        "toasts": toasts.collect::<Vec<_>>(),
        "browsers": browsers(),
        "kept": plain(Value::Object(kept.collect())),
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
        Reflect::set(&object, &name.into(), &does).unwrap();
    };
    offer("show", show);
    offer("answers", answer);
    offer("set", |state| {
        if let Some(app) = shown_app() {
            fill(&app, &serde_json::from_str(state).unwrap());
        }
    });
    let hear = move || {
        let _screens = screens.enter();
        heard()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    Reflect::set(&object, &"heard".into(), &hear).unwrap();
    let window = page::window().unwrap();
    Reflect::set(window.unchecked_ref(), &"stage".into(), &object).unwrap();
}

#[component]
pub fn Walks() -> Element {
    use_hook(offer);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            // Where the panel goes. Without one the panel makes its own, beside the walk.
            div { id: "command-terminal-layer-root" }
            for shown in shown {
                div { key: "{shown.turn}",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown {
        walk, main, app, ..
    } = shown;
    use_app(&main, |made| {
        let mut state = json!({ "project": "p", "isVisible": true });
        let more = walk.state.as_object().cloned().unwrap_or_default();
        state.as_object_mut().unwrap().extend(more);
        fill(&made, &state);
        app.replace(Some(made));
    });
    match walk.draw.as_str() {
        "Panel" => rsx! {
            Panel { main: Main(main) }
        },
        "Detached" => rsx! {
            Detached { main: Main(main) }
        },
        "Control" => rsx! {
            Control {}
        },
        other => panic!("there is no {other}"),
    }
}

#[derive(Clone)]
struct Main(Rc<MainProcess>);

impl PartialEq for Main {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Panel(main: Main) -> Element {
    let page = kangentic_ui_command_bar::command_terminal_page::use_command_terminal_page();
    let is_open = use_store(page.sessions.store(), |state| state.command_bar_visible);
    use_close_command_window_on_removal(&page);
    let onhide = move |()| {
        main.0.hear(json!(["told", ["hide"]]));
        page.sessions.set(|state| state.command_bar_visible = false);
    };
    rsx! {
        if is_open {
            CommandTerminalLayer { onhide }
        }
        CommandTerminalBrowserBridge { scope_project_id: None }
        CommandTerminalBrowserHost { scope_project_id: None }
    }
}

#[component]
fn Detached(main: Main) -> Element {
    let page = kangentic_ui_command_bar::command_terminal_page::use_command_terminal_page();
    use_close_command_window_on_removal(&page);
    let onhide = move |()| main.0.hear(json!(["told", ["hide"]]));
    rsx! {
        div { display: "flex", height: "700px",
            CommandTerminalBrowserBridge { scope_project_id: Some("p".to_owned()) }
            CommandTerminalLayer { onhide, host: CommandTerminalHost::Window }
            CommandTerminalBrowserHost { scope_project_id: Some("p".to_owned()) }
        }
    }
}

#[component]
fn Control() -> Element {
    let page = kangentic_ui_command_bar::command_terminal_page::use_command_terminal_page();
    let is_open = use_store(page.sessions.store(), |state| state.command_bar_visible);
    let control = use_command_terminal_control(is_open);
    let says = json!([
        control.tone,
        control.count,
        control.opening,
        control.tip,
        control.keys
    ]);
    rsx! {
        div {
            CommandTerminalControlMark { control, size: 20.0, test_id_prefix: "walk" }
            p { "{says}" }
        }
    }
}
