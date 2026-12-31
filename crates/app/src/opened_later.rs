//! The page of a window that waits for its open (`crates/main/window/src/waiting_window.rs`). Its program is loaded and compiled, and has
//! drawn nothing and asked nothing. So nothing in it can be out of date.

/// Tells the page of the main window to wait. Another page never gets it.
pub const WAITS_ARGUMENT: &str = "--kangentic-waits";

/// On `window`, once the window is open. A page that is still loading, or that loads again, finds it there.
#[cfg(target_family = "wasm")]
const IS_OPEN: &str = "__kangenticIsOpen";
#[cfg(target_family = "wasm")]
const OPENS: &str = "kangentic-opens";

/// Runs in the page when its window opens, and after each load from then on. The second time it changes nothing.
#[cfg(not(target_family = "wasm"))]
pub const OPEN_PAGE: &str =
    "window.__kangenticIsOpen = true; window.dispatchEvent(new Event('kangentic-opens'));";

/// Calls `begin` at once, or when the window of a page that waits opens.
#[cfg(target_family = "wasm")]
pub fn when_open(arguments: &[String], begin: impl FnOnce() + 'static) {
    use js_sys::Reflect;
    use wasm_bindgen::prelude::*;
    use web_sys::AddEventListenerOptions;

    let waits = arguments.iter().any(|argument| argument == WAITS_ARGUMENT);
    let Some(window) = web_sys::window().filter(|_| waits) else {
        return begin();
    };
    let is_open = Reflect::get(&window, &IS_OPEN.into()).is_ok_and(|is_open| is_open.is_truthy());
    if is_open {
        return begin();
    }
    let begin = Closure::once_into_js(begin);
    let options = AddEventListenerOptions::new();
    options.set_once(true);
    // Fails only for a handler that is not a function.
    let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
        OPENS,
        begin.unchecked_ref(),
        &options,
    );
}
