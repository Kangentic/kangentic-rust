//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_ui_common::page;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::desk::Answers;
use crate::shown_tabs::{OneTab, ShownTabs};

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    width: Option<f64>,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    answers: Answers,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    tabs: ShownTabs,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// The classes of the page before the first walk, which a theme in one changes.
static PAGE_CLASS: GlobalSignal<Option<String>> = Signal::global(|| None);

fn restore_page_class() {
    let page = page::window().and_then(|window| window.document()?.document_element());
    let Some(page) = page else {
        return;
    };
    let first = PAGE_CLASS.peek().clone();
    if let Some(first) = first {
        page.set_class_name(&first);
    } else {
        *PAGE_CLASS.write() = Some(page.class_name());
    }
}

/// The time in both pages: 2026-11-02T09:05:00.000Z.
const NOW: i64 = 1_793_610_300_000;

fn show(walk: Option<Walk>) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    restore_page_class();
    let tabs = ShownTabs::new(&walk.state, walk.answers.clone(), Rc::new(|| NOW));
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown { walk, tabs, turn });
}

fn shown_tabs() -> Option<ShownTabs> {
    SHOWN.peek().as_ref().map(|shown| shown.tabs.clone())
}

fn heard() -> String {
    let nothing = || json!({ "asked": [], "toasts": [] });
    shown_tabs()
        .map_or_else(nothing, |tabs| tabs.heard())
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
    offer("show", |text| match serde_json::from_str(text) {
        Ok(walk) => show(walk),
        Err(error) => tracing::error!(%error, "a walk could not be read"),
    });
    offer("set", |text| {
        if let (Some(tabs), Ok(state)) = (shown_tabs(), serde_json::from_str(text)) {
            tabs.fill(&state);
        }
    });
    offer("answers", |text| {
        if let (Some(tabs), Ok(answers)) = (shown_tabs(), serde_json::from_str::<Answers>(text)) {
            tabs.main.answers.borrow_mut().extend(answers);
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

/// The page of `../original/index.html`.
#[component]
pub fn Walks() -> Element {
    use_hook(offer);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            for shown in shown {
                div {
                    key: "{shown.turn}",
                    // As wide as the settings panel's own column.
                    style: "width: {shown.walk.width.unwrap_or(544.0)}px; margin: 24px",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    shown.tabs.provide();
    rsx! {
        OneTab { tab: shown.walk.draw, state: shown.walk.state }
    }
}
