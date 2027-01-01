//! What the components ask of the page. All of it but what the app adds is `kangentic_page`.

use dioxus::prelude::*;
pub use kangentic_page::page::*;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// A pointer event with parts of a pixel, which `web-sys` leaves out.
    type Pointed;
    #[wasm_bindgen(method, getter, js_name = clientX)]
    fn client_x(this: &Pointed) -> f64;
    #[wasm_bindgen(method, getter, js_name = clientY)]
    fn client_y(this: &Pointed) -> f64;
}

/// Where a mouse event was, in the window.
#[must_use]
pub fn place_of(event: &web_sys::Event) -> Option<(f64, f64)> {
    let event = event.dyn_ref::<web_sys::MouseEvent>()?;
    let event = event.unchecked_ref::<Pointed>();
    Some((event.client_x(), event.client_y()))
}

/// Which of Ctrl, Cmd, Alt and Shift were held for a click.
#[must_use]
pub fn click_modifiers(event: &MouseEvent) -> ClickModifiers {
    let held = event.modifiers();
    ClickModifiers {
        ctrl_key: held.ctrl(),
        meta_key: held.meta(),
        alt_key: held.alt(),
        shift_key: held.shift(),
    }
}

/// A right click that an element kept from the rest of the page. Its `detail` is the click.
pub const SYSTEM_MENU_EVENT: &str = "kangentic:system-menu";

/// Leaves a right click to the system's own menu when no other listener may hear it. Electron's `context-menu` comes
/// however the page stopped the event, unless it prevented the default.
pub fn leave_to_system_menu(event: &web_sys::Event) {
    event.stop_immediate_propagation();
    let about = web_sys::CustomEventInit::new();
    about.set_detail(event);
    if let Some(window) = window()
        && let Ok(left) = web_sys::CustomEvent::new_with_event_init_dict(SYSTEM_MENU_EVENT, &about)
    {
        // Fails only for an event that is on its way already.
        let _ = window.dispatch_event(&left);
    }
}

/// [`stop`] for `onContextMenu`.
pub fn stop_context_menu(event: &Event<MouseData>) {
    event.stop_propagation();
    if let Some(event) = event.web() {
        leave_to_system_menu(&event);
    }
}
