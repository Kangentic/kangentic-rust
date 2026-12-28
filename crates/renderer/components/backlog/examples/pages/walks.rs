//! The stage as `../original/walk.ts` finds it: `window.stage`.

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_core_link::Failure;
use kangentic_ui_common::page;
use kangentic_ui_stores_board::screen::Screens;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::stage::{self, HeldCore, Stage};

fn offer(core: &HeldCore) {
    let object = Object::new();
    let offer = |name: &str, does: JsValue| {
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    let (screens, shows) = (Screens::here(), core.clone());
    let show = move |walk: String| {
        let _screens = screens.enter();
        match serde_json::from_str(&walk) {
            Ok(walk) => stage::show(&shows, walk),
            Err(error) => tracing::error!(%error, "a walk could not be read"),
        }
    };
    offer(
        "show",
        Closure::<dyn FnMut(String)>::new(show).into_js_value(),
    );
    let answers = core.clone();
    let answer = move |channel: String, value: String| {
        let answer = serde_json::from_str(&value);
        answers.answer(
            &channel,
            answer.map_err(|error| Failure::new("Error", error.to_string())),
        );
    };
    offer(
        "answer",
        Closure::<dyn FnMut(String, String)>::new(answer).into_js_value(),
    );
    let refuses = core.clone();
    let refuse = move |channel: String, message: String| {
        refuses.answer(&channel, Err(Failure::new("Error", message)));
    };
    offer(
        "refuse",
        Closure::<dyn FnMut(String, String)>::new(refuse).into_js_value(),
    );
    let hears = core.clone();
    let heard = move || serde_json::Value::from(hears.heard()).to_string();
    offer(
        "heard",
        Closure::<dyn FnMut() -> String>::new(heard).into_js_value(),
    );
    if let Some(window) = page::window() {
        let _ = Reflect::set(&window, &"stage".into(), &object);
    }
}

#[component]
pub fn Walks() -> Element {
    let core = use_context_provider(HeldCore::default);
    use_hook(|| offer(&core));
    rsx! {
        Stage {}
    }
}
