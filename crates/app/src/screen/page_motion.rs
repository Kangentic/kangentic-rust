//! `force-prefers-no-reduced-motion` of the original on macOS: the app's movement never follows the system. Chromium takes
//! a switch for that and GTK a setting. `WKWebView` has neither, so there the page answers its own question with no.

use js_sys::{Array, Function, Reflect};
use kangentic_ui_common::page::{self, Listener};
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

use crate::window_arguments::{computer, window_arguments};

const REDUCED: &str = "(prefers-reduced-motion: reduce)";
const NOT_REDUCED: &str = "(prefers-reduced-motion: no-preference)";
const NEVER: &str = "not all";

/// Hears new style files for as long as what comes back is kept. None on the other systems.
pub fn keep_moving() -> Option<Listener> {
    let arguments = window_arguments();
    let (platform, _) = computer(&arguments)?;
    if platform != "darwin" {
        return None;
    }
    let window = page::window()?;
    // Also when the system asks for nothing yet, because a person can change that while the app runs.
    answer_with_no(&window);
    change_styles();
    // A style file tells no parent that it is there, so this hears it on the way down. The window is never told.
    let document = page::document()?;
    Some(Listener::capture(&document, "load", |_| change_styles()))
}

/// Every screen asks `matchMedia` with one text.
fn answer_with_no(window: &web_sys::Window) {
    let Some(ask) = Reflect::get(window, &"matchMedia".into())
        .ok()
        .and_then(|ask| ask.dyn_into::<Function>().ok())
    else {
        return;
    };
    let of = window.clone();
    let answer = Closure::<dyn Fn(String) -> JsValue>::new(move |query: String| {
        let query = if query == REDUCED { NEVER } else { &query };
        ask.call1(&of, &query.into()).unwrap_or(JsValue::NULL)
    });
    // Fails only where the page may not change its window, and then it moves as the system says.
    let _ = Reflect::set(window, &"matchMedia".into(), &answer.into_js_value());
}

fn read(of: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(of, &name.into()).ok()?;
    (!value.is_undefined() && !value.is_null()).then_some(value)
}

fn change_styles() {
    let Some(sheets) = page::document().and_then(|page| read(&page, "styleSheets")) else {
        return;
    };
    for sheet in Array::from(&sheets).iter() {
        change_rules(&sheet);
    }
}

/// The rules of a sheet or of a rule, and those in them.
fn change_rules(of: &JsValue) {
    let Some(rules) = read(of, "cssRules") else {
        return;
    };
    for rule in Array::from(&rules).iter() {
        if let Some(media) = read(&rule, "media") {
            let text = read(&media, "mediaText").and_then(|text| text.as_string());
            let changed = text.and_then(|text| without_question(&text));
            if let Some(changed) = changed {
                // Without it this rule goes on following the setting of the system.
                let _ = Reflect::set(&media, &"mediaText".into(), &changed.into());
            }
        }
        change_rules(&rule);
    }
}

/// None for a rule that asks for something else.
fn without_question(media: &str) -> Option<&'static str> {
    match media {
        REDUCED => Some(NEVER),
        NOT_REDUCED => Some("all"),
        _ => None,
    }
}
