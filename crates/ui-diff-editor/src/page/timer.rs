//! Timers and frames that stop when their holder goes away, apart from those of `ui-common` as in `listen.rs`.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use super::{Error, window};

pub(super) struct Timer {
    id: i32,
    _run: Closure<dyn FnMut()>,
}

impl Timer {
    pub(super) fn after(milliseconds: i32, run: impl FnMut() + 'static) -> Result<Self, Error> {
        let run = Closure::<dyn FnMut()>::new(run);
        let id = window()?.set_timeout_with_callback_and_timeout_and_arguments_0(
            run.as_ref().unchecked_ref(),
            milliseconds,
        )?;
        Ok(Self { id, _run: run })
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Ok(window) = window() {
            window.clear_timeout_with_handle(self.id);
        }
    }
}

/// The next frame the page draws.
pub(super) struct Frame {
    id: i32,
    _run: Closure<dyn FnMut()>,
}

impl Frame {
    pub(super) fn next(run: impl FnMut() + 'static) -> Result<Self, Error> {
        let run = Closure::<dyn FnMut()>::new(run);
        let id = window()?.request_animation_frame(run.as_ref().unchecked_ref())?;
        Ok(Self { id, _run: run })
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Ok(window) = window() {
            // It has run already when this fails.
            window.cancel_animation_frame(self.id).ok();
        }
    }
}
