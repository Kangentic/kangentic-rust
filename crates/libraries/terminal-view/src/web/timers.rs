//! The timers and frames of one window, with the numbers the browser gives them kept whole.
//!
//! `web-sys` keeps such a number in 32 bits. A page whose clock is replaced, as Playwright does it, gives numbers from
//! 10^12 up. Cut to 32 bits they name no timer, so it rings after its closure is gone. `page_timers` of `page` is
//! the same for the page the program runs in, and needs Dioxus.

use js_sys::Function;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// A `Window`, with the calls `web-sys` cuts short.
    pub(super) type Timers;

    #[wasm_bindgen(method, catch, js_name = setTimeout)]
    pub(super) fn set_timeout(
        this: &Timers,
        call: &Function,
        milliseconds: i32,
    ) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, catch, js_name = setInterval)]
    pub(super) fn set_interval(
        this: &Timers,
        call: &Function,
        milliseconds: i32,
    ) -> Result<f64, JsValue>;
    /// Ends one that repeats too.
    #[wasm_bindgen(method, js_name = clearTimeout)]
    pub(super) fn clear_timeout(this: &Timers, id: f64);
    #[wasm_bindgen(method, catch, js_name = requestAnimationFrame)]
    pub(super) fn request_animation_frame(this: &Timers, call: &Function) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, js_name = cancelAnimationFrame)]
    pub(super) fn cancel_animation_frame(this: &Timers, id: f64);
}

pub(super) fn timers_of(window: &web_sys::Window) -> &Timers {
    window.unchecked_ref()
}
