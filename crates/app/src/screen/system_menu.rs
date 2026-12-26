//! A right click that nothing in the page took opens the system's own menu, as `context-menu` does in the original. The
//! window's program shows it (`window_menu.rs`).

use js_sys::Reflect;
use kangentic_i18n::language;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_kit::link::tell_window;
use serde_json::json;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, MouseEvent};

use crate::menu_click::MenuClick;

/// `mediaType === 'image' && hasImageContents`, and its address.
fn picture_under(event: &MouseEvent) -> Option<String> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    let read = |name: &str| Reflect::get(&target, &JsValue::from_str(name)).ok();
    let is_drawn = target.tag_name() == "IMG" && read("naturalWidth")?.as_f64()? > 0.0;
    is_drawn.then(|| read("currentSrc")?.as_string())?
}

/// Hears it for as long as what comes back is kept. A pop-out has no menu for pictures.
pub fn open_system_menu(is_main_window: bool) -> Option<Listener> {
    let window = page::window()?;
    Some(Listener::bubble(&window, "contextmenu", move |event| {
        if event.default_prevented() {
            return;
        }
        // The browser would show a menu of its own.
        event.prevent_default();
        let Some(event) = event.dyn_ref::<MouseEvent>() else {
            return;
        };
        // The press before it has moved the keyboard to where it landed.
        let focused = page::document().and_then(|page| page.active_element());
        let can_paste = focused.is_some_and(|element| element.matches(":read-write").unwrap_or(false));
        let click = MenuClick {
            x: f64::from(event.client_x()),
            y: f64::from(event.client_y()),
            can_paste,
            picture: picture_under(event).filter(|_| is_main_window),
            language: language().code().to_owned(),
        };
        spawn_local(async move {
            // Fails only in a plain browser, which has no such menu.
            if let Err(error) = tell_window("system_menu", &[("click", json!(click))]).await {
                tracing::debug!(%error, "no menu of the system");
            }
        });
    }))
}
