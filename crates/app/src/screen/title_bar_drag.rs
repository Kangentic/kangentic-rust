//! The title bar moves its window, and a double click there makes it large. In the original `-webkit-app-region` does both,
//! and Chromium knows it on every system. WebKit does not, so on macOS the page asks the window's program.
//!
//! As in Chromium the areas are rectangles, whatever lies over them: each element that drags adds its own, and each that
//! does not takes its own away, in the order of the page. The page hears nothing of a press on such an area.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_shared_types::ipc;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_kit::link::tell_window;
use serde_json::{Value, json};
use wasm_bindgen::JsCast as _;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, MouseEvent};

use crate::window_arguments::{computer, window_arguments};

/// The two that `title_bar.rs` and `original.css` have.
const DRAGS: &str = r#"[style*="-webkit-app-region:drag"], .os-title-bar"#;
const STAYS: &str = r#"[style*="-webkit-app-region:no-drag"], .os-title-bar :is(button, a, input, textarea, select, [role="button"], [role="menuitem"], [contenteditable="true"], [data-no-drag])"#;

/// All that one press can give.
const PRESSES: [&str; 10] = [
    "pointerdown",
    "mousedown",
    "pointermove",
    "mousemove",
    "pointerup",
    "mouseup",
    "click",
    "dblclick",
    "auxclick",
    "contextmenu",
];

/// Whether a press there moves the window.
fn is_dragged_at(x: f64, y: f64) -> bool {
    let Some(areas) = page::document()
        .and_then(|page| page.query_selector_all(&format!("{DRAGS}, {STAYS}")).ok())
    else {
        return false;
    };
    let mut is_dragged = false;
    for index in 0..areas.length() {
        let Some(area) = areas
            .get(index)
            .and_then(|area| area.dyn_into::<Element>().ok())
        else {
            continue;
        };
        let place = area.get_bounding_client_rect();
        if (place.left()..place.right()).contains(&x) && (place.top()..place.bottom()).contains(&y)
        {
            is_dragged = !area.matches(STAYS).unwrap_or(false);
        }
    }
    is_dragged
}

fn tell(command: &'static str, given: Vec<(&'static str, Value)>) {
    spawn_local(async move {
        if let Err(error) = tell_window(command, &given).await {
            tracing::debug!(%error, "the title bar does nothing");
        }
    });
}

fn move_window() {
    tell("window_drag", Vec::new());
}

/// The same as the button for it, which makes a large window small again.
fn make_large() {
    let given = vec![
        ("name", json!(ipc::WINDOW_MAXIMIZE)),
        ("params", json!("null")),
    ];
    tell("core_request", given);
}

/// Whether WebKit draws the page. What Chromium does by itself, the page asks the window's program for there.
pub fn is_webkit() -> bool {
    !web_sys::css::supports_with_value("-webkit-app-region", "drag").unwrap_or(true)
}

/// Hears it for as long as what comes back is kept. None where the browser does it by itself.
pub fn drag_by_title_bar() -> Option<Vec<Listener>> {
    computer(&window_arguments())?;
    if !is_webkit() {
        return None;
    }
    let window = page::window()?;
    // Whether the press that is on now began on the title bar.
    let is_on = Rc::new(Cell::new(false));
    let listeners = PRESSES.map(|name| {
        let is_on = Rc::clone(&is_on);
        Listener::capture(&window, name, move |event| hear(&event, name, &is_on))
    });
    let mut listeners = Vec::from(listeners);
    // What a key gives is no part of the press before it: a click, or the menu of the menu key.
    listeners.push(Listener::capture(&window, "keydown", move |_| {
        is_on.set(false)
    }));
    Some(listeners)
}

fn hear(event: &Event, name: &str, is_on: &Cell<bool>) {
    let Some(event) = event.dyn_ref::<MouseEvent>() else {
        return;
    };
    let at = || is_dragged_at(f64::from(event.client_x()), f64::from(event.client_y()));
    // What began on the page stays the page's, such as a card that is dropped over the title bar.
    // WebKit leaves the first of the two out when it missed the end of the press before.
    if name == "pointerdown" || name == "mousedown" {
        is_on.set(at());
    }
    let is_move = name == "pointermove" || name == "mousemove";
    // The page or a key made such a click, and no mouse.
    let is_made = name == "click" && event.detail() == 0;
    if !is_on.get() || is_made || (is_move && event.buttons() & 1 == 0) {
        return;
    }
    event.stop_immediate_propagation();
    if name != "pointerdown" {
        event.prevent_default();
    }
    let is_double = event.detail() == 2;
    match name {
        _ if event.button() != 0 => {}
        // macOS makes it large when the button is let go, and only where it was pressed.
        "mousedown" if !is_double => move_window(),
        "mouseup" if is_double && at() => make_large(),
        _ => {}
    }
}
