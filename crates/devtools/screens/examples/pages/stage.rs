//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/walks.tsx`.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_devtools_screens::actions::use_dev_actions_provider;
use kangentic_devtools_screens::renderer::dev_tools_sections::DevToolsSections;
use kangentic_devtools_screens::renderer::test_harness::TestHarness;
use kangentic_shared_types::AppConfig;
use kangentic_ui_common::page;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingUpdate, SettingsPanelProvider};
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::fake_app::{FakeApp, Given, Scenario, Talk, next_random};

const COLLAPSED: &str = "kangentic.devTestHarness.collapsed";

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    width: Option<f64>,
    #[serde(default)]
    state: Map<String, Value>,
    #[serde(default)]
    answers: HashMap<String, Given>,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    app: Rc<FakeApp>,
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
/// The switches that somebody set.
static DEVELOPER: GlobalSignal<Map<String, Value>> = Signal::global(Map::new);

fn shown_now() -> Option<Shown> {
    SHOWN.peek().clone()
}

fn collapsed(set: Option<bool>) -> Option<String> {
    let storage = page::window()?.local_storage().ok()??;
    // A page that may not keep anything fails here, and its walks then differ.
    match set {
        Some(true) => drop(storage.set_item(COLLAPSED, "true")),
        Some(false) => drop(storage.remove_item(COLLAPSED)),
        None => {}
    }
    storage.get_item(COLLAPSED).ok()?
}

/// The page's `Math.random` from here on, the same one as the original's page has.
fn throw_dice(seed: u64) {
    let state = Cell::new(seed);
    let random = Closure::<dyn FnMut() -> f64>::new(move || next_random(&state)).into_js_value();
    if let Ok(math) = Reflect::get(&js_sys::global(), &"Math".into()) {
        // Fails only for an object that takes no properties.
        let _ = Reflect::set(&math, &"random".into(), &random);
    }
}

fn fill(state: &Map<String, Value>) {
    if let Some(developer) = state.get("developer") {
        *DEVELOPER.write() = developer.as_object().cloned().unwrap_or_default();
    }
}

fn show(walk: Option<Walk>) {
    SHOWN.write().take();
    let Some(walk) = walk else { return };
    let scenario: Scenario = serde_json::from_value(walk.state.clone().into()).unwrap_or_default();
    let talk = Rc::new(Talk::default());
    talk.says.borrow_mut().extend(walk.answers.clone());
    let app = Rc::new(FakeApp::new(&scenario, talk.clone()));
    DEVELOPER.write().clear();
    fill(&walk.state);
    collapsed(Some(walk.state.get("collapsed") == Some(&true.into())));
    throw_dice(scenario.seed.unwrap_or(1));
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk,
        app,
        talk,
        turn,
    });
}

fn heard() -> String {
    let said = shown_now().map(|shown| shown.talk.said.take());
    let mut said = said.unwrap_or_default();
    // Only a store gets the status of the updater, so the order of its keys says nothing.
    let updates = said.iter_mut().filter(|said| said[0] == "updateStatus");
    updates.for_each(|said| said[1].as_object_mut().into_iter().for_each(Map::sort_keys));
    json!({ "said": said, "collapsed": collapsed(None) }).to_string()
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
        if let (Some(shown), Ok(state)) = (
            shown_now(),
            serde_json::from_str::<Map<String, Value>>(text),
        ) {
            if let Some(project) = state.get("project") {
                shown.app.open(project);
            }
            fill(&state);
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

/// Stops what moves, and shows the light theme when the address has `theme=light`. Without a theme class it is `night`.
fn dress() {
    let address = page::window().and_then(|window| window.location().search().ok());
    let root = page::document().and_then(|document| document.document_element());
    if let Some(root) = root {
        // Fails only for a name that is no class.
        let _ = root.class_list().add_1("no-motion");
        if address.is_some_and(|address| address.contains("theme=light")) {
            let _ = root.class_list().add_1("theme-light");
        }
    }
}

/// The page of `examples/original/walks.html`.
#[component]
pub fn Walks() -> Element {
    use_hook(|| {
        offer();
        dress();
    });
    rsx! {
        main { "data-walk": "true",
            for shown in SHOWN() {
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
    use_dev_actions_provider(|| app);
    let update_setting = use_callback(move |SettingUpdate { patch, scope, .. }: SettingUpdate| {
        if let Some(developer) = patch.0.get("developer").and_then(Value::as_object) {
            DEVELOPER.write().extend(developer.clone());
        }
        talk.say("setting", [json!(patch), scope.as_str().into()]);
    });
    if walk.draw == "harness" {
        return rsx! {
            TestHarness {}
        };
    }
    let global_config = AppConfig {
        developer: serde_json::from_value(DEVELOPER().into()).ok(),
        ..AppConfig::default()
    };
    rsx! {
        SettingsPanelProvider { update_setting, DevToolsSections { global_config } }
    }
}
