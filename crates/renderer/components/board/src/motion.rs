//! What the board's two motions ask of the page.

pub mod resting_transform;
pub mod run_order_slide;
pub mod use_board_drag_drop;
pub mod use_run_order_motion;

use kangentic_ui_common::page;
use kangentic_ui_utils_text::look::motion_reduced::{
    NO_MOTION_CLASS, motion_reduced as is_reduced,
};
use serde_json::Value;
use wasm_bindgen::prelude::*;
use web_sys::Element;

/// After the board arrives, the first reloads settle what it shows. Nothing moves until this has passed.
pub(crate) const ARRIVAL_QUIET_MS: f64 = 1000.0;

#[wasm_bindgen]
extern "C" {
    /// `Element.animate`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, js_name = animate)]
    fn play(this: &Animated, keyframes: &JsValue, options: &JsValue) -> Animation;

    pub(crate) type Animation;
    #[wasm_bindgen(method)]
    pub(crate) fn cancel(this: &Animation);
    #[wasm_bindgen(method, getter, js_name = playState)]
    fn play_state(this: &Animation) -> String;
}

impl Animation {
    pub(crate) fn is_over(&self) -> bool {
        matches!(self.play_state().as_str(), "finished" | "idle")
    }
}

/// `motionReduced`. With no page nobody asked for less motion, so a test draws what most people see.
pub(crate) fn motion_reduced() -> bool {
    let Some(window) = page::window() else {
        return false;
    };
    let root = window
        .document()
        .and_then(|document| document.document_element());
    let Some(root) = root else {
        return false;
    };
    is_reduced(root.class_list().contains(NO_MOTION_CLASS), || {
        let query = window.match_media("(prefers-reduced-motion: reduce)");
        query.ok().flatten().is_some_and(|query| query.matches())
    })
}

/// Moves an element from the first keyframe to the last. `None` when the browser takes no such keyframes.
pub(crate) fn animate(
    element: &Element,
    keyframes: &Value,
    duration_ms: f64,
    easing: &str,
) -> Option<Animation> {
    let as_js = |value: &Value| js_sys::JSON::parse(&value.to_string()).ok();
    let options = serde_json::json!({ "duration": duration_ms, "easing": easing });
    let element = element.unchecked_ref::<Animated>();
    Some(element.play(&as_js(keyframes)?, &as_js(&options)?))
}
