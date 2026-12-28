//! `navigator.clipboard` where WebKit draws the page. Electron lets the app read and write the clipboard at any time.
//! WebKit refuses a page that reads it, or puts a button in front of the person first, and it lets a page write only
//! while a key or a button is pressed. So there the window's program does both, and no screen knows of it.

use js_sys::{Object, Promise, Reflect};
use kangentic_ui_common::page;
use kangentic_ui_kit::link::{ask_window, tell_window};
use serde_json::json;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::future_to_promise;

use super::title_bar_drag::is_webkit;
use crate::window_arguments::{computer, window_arguments};

/// Does nothing on Windows, and outside of the app's window.
pub fn use_window_clipboard() {
    if computer(&window_arguments()).is_none() || !is_webkit() {
        return;
    }
    let Some(navigator) = page::window().map(|window| window.navigator()) else {
        return;
    };
    let clipboard = Reflect::get(&navigator, &"clipboard".into())
        .ok()
        .filter(JsValue::is_object)
        .unwrap_or_else(|| Object::new().into());
    let read = Closure::<dyn Fn() -> Promise>::new(|| {
        future_to_promise(async {
            let text = ask_window::<String>("clipboard_read", &[]).await;
            text.map(Into::into)
                .map_err(|error| error.to_string().into())
        })
    });
    let write = Closure::<dyn Fn(String) -> Promise>::new(|text: String| {
        future_to_promise(async move {
            let written = tell_window("clipboard_write", &[("text", json!(text))]).await;
            written
                .map(|()| JsValue::UNDEFINED)
                .map_err(|error| error.to_string().into())
        })
    });
    set(&clipboard, "readText", &read.into_js_value());
    set(&clipboard, "writeText", &write.into_js_value());
    set(&navigator, "clipboard", &clipboard);
}

/// An own property goes before the one of the browser, which may not be written.
fn set(on: &JsValue, name: &str, value: &JsValue) {
    let property = Object::new();
    // Fail only on an object that is frozen, and then WebKit asks the person.
    let _ = Reflect::set(&property, &"value".into(), value);
    let _ = Reflect::set(&property, &"configurable".into(), &true.into());
    let _ = Reflect::set(&property, &"writable".into(), &true.into());
    let _ = Reflect::define_property(on.unchecked_ref::<Object>(), &name.into(), &property);
}
