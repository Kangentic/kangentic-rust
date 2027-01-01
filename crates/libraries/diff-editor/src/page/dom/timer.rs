//! Timers and frames that stop when their holder goes away, apart from those of `ui-common` as in `listen.rs`.
//!
//! `web-sys` keeps their numbers in 32 bits. A page whose clock is replaced, as Playwright does it, gives numbers from
//! 10^12 up. Cut to 32 bits they name no timer, so it rings after its closure is gone. `page_timers` of `page` is the
//! same, but that crate needs Dioxus, and this one does without.

use js_sys::Function;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::page::{Error, window};

#[wasm_bindgen]
extern "C" {
    /// A `Window`, with the calls `web-sys` cuts short.
    type Timers;

    #[wasm_bindgen(method, catch, js_name = setTimeout)]
    fn set_timeout(this: &Timers, call: &Function, milliseconds: i32) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, js_name = clearTimeout)]
    fn clear_timeout(this: &Timers, id: f64);
    #[wasm_bindgen(method, catch, js_name = requestAnimationFrame)]
    fn request_animation_frame(this: &Timers, call: &Function) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, js_name = cancelAnimationFrame)]
    fn cancel_animation_frame(this: &Timers, id: f64);
}

fn timers() -> Result<Timers, Error> {
    Ok(window()?.unchecked_into())
}

pub(in crate::page) struct Timer {
    id: f64,
    _run: Closure<dyn FnMut()>,
}

impl Timer {
    pub(in crate::page) fn after(
        milliseconds: i32,
        run: impl FnMut() + 'static,
    ) -> Result<Self, Error> {
        let run = Closure::<dyn FnMut()>::new(run);
        let id = timers()?.set_timeout(run.as_ref().unchecked_ref(), milliseconds)?;
        Ok(Self { id, _run: run })
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Ok(timers) = timers() {
            timers.clear_timeout(self.id);
        }
    }
}

/// The next frame the page draws.
pub(in crate::page) struct Frame {
    id: f64,
    _run: Closure<dyn FnMut()>,
}

impl Frame {
    pub(in crate::page) fn next(run: impl FnMut() + 'static) -> Result<Self, Error> {
        let run = Closure::<dyn FnMut()>::new(run);
        let id = timers()?.request_animation_frame(run.as_ref().unchecked_ref())?;
        Ok(Self { id, _run: run })
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Ok(timers) = timers() {
            timers.cancel_animation_frame(self.id);
        }
    }
}
