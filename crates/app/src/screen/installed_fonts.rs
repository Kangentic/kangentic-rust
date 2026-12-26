//! `queryLocalFonts` where WebKit draws the page. Only Chromium tells a page which fonts the computer has, and the
//! list for the terminal's font starts from that. So there the window's program names the families, and the page finds
//! those with letters of one width as ever.

use js_sys::{Array, Object, Promise, Reflect};
use kangentic_ui_common::page;
use kangentic_ui_kit::link::ask_window;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::future_to_promise;

use super::title_bar_drag::is_webkit;
use crate::window_arguments::{computer, window_arguments};

/// Does nothing on Windows, and outside of the app's window.
pub fn use_installed_fonts() {
    if computer(&window_arguments()).is_none() || !is_webkit() {
        return;
    }
    let Some(window) = page::window() else {
        return;
    };
    let query = Closure::<dyn Fn() -> Promise>::new(|| future_to_promise(faces()));
    // Fails only on an object that is frozen, and then the list stays empty.
    let _ = Reflect::set(&window, &"queryLocalFonts".into(), &query.into_js_value());
}

/// One face for each family, with the part of it that the list reads.
async fn faces() -> Result<JsValue, JsValue> {
    let families = ask_window::<Vec<String>>("font_families", &[]).await;
    let families = families.map_err(|error| JsValue::from(error.to_string()))?;
    let face = |family: String| {
        let face = Object::new();
        Reflect::set(&face, &"family".into(), &family.into())?;
        Ok(face)
    };
    let faces: Result<Array, JsValue> = families.into_iter().map(face).collect();
    Ok(faces?.into())
}
