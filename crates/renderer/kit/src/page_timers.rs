//! The browser's timers and frames, with the numbers it gives them kept whole.
//!
//! `web-sys` keeps such a number in 32 bits. A browser never gives a larger one, but a page whose clock is replaced
//! gets them from 10^12 up, as Playwright does it. Cut to 32 bits such a number names no timer, so clearing it does
//! nothing, and the timer rings after its closure is gone.
//!
//! Call them only where there is a page.

use js_sys::Function;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    pub fn set_timeout(call: &Function, milliseconds: i32) -> f64;
    #[wasm_bindgen(js_name = clearTimeout)]
    pub fn clear_timeout(id: f64);
    #[wasm_bindgen(js_name = setInterval)]
    pub fn set_interval(call: &Function, milliseconds: i32) -> f64;
    #[wasm_bindgen(js_name = clearInterval)]
    pub fn clear_interval(id: f64);
    #[wasm_bindgen(js_name = requestAnimationFrame)]
    pub fn request_animation_frame(call: &Function) -> f64;
    #[wasm_bindgen(js_name = cancelAnimationFrame)]
    pub fn cancel_animation_frame(id: f64);
}
