//! The sign on the canvas that the Designer works: an edge around it, and its dots in the accent color. 0.74.0 has
//! none. It is `DesignerSign.tsx` of the desktop app after it.
//!
//! A canvas that is open is a window over this page, and its own page then draws both (`ViewerSays::DrawsEdge`).
//! What is here is for the overview, for a page that has not come yet, and for the web demo, where a page is an element.
//!
//! Both change only their opacity, take no pointer and lie under the floating controls. One that is drawn while the
//! Designer works already is there at once, because a transition does not run for what was not there before.

use dioxus::prelude::*;
use js_sys::{Array, Object, Reflect};
use kangentic_shared_content::artifacts::designer_sign::{
    DESIGNER_FADE_OUT_MS, designer_breath_start,
};
use kangentic_ui_common::page::{self, Timeout, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::use_artifacts_app;

#[wasm_bindgen]
extern "C" {
    /// `Element.getAnimations`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, js_name = getAnimations)]
    fn animations(this: &Animated, options: &JsValue) -> Array;

    #[wasm_bindgen(js_name = CSSAnimation)]
    type CssAnimation;
    #[wasm_bindgen(method, setter, js_name = startTime)]
    fn set_start_time(this: &CssAnimation, start: f64);
}

/// Puts each breath in this element in step with the clock on the wall. The canvas's own page has another timeline
/// and does the same, so the edge and the dots there breathe together.
fn anchor_breath(element: &web_sys::Element) {
    let Some(clock) = page::window().and_then(|window| window.performance()) else {
        return;
    };
    let options = Object::new();
    // A new object takes every property.
    let _ = Reflect::set(&options, &"subtree".into(), &JsValue::TRUE);
    let start = designer_breath_start(clock.time_origin());
    for animation in element
        .unchecked_ref::<Animated>()
        .animations(&options)
        .iter()
    {
        // The fade is a transition, which keeps its own start.
        if let Some(breath) = animation.dyn_ref::<CssAnimation>() {
            breath.set_start_time(start);
        }
    }
}

#[component]
fn SignLayer(working: bool, class: &'static str, test_id: &'static str) -> Element {
    let app = use_artifacts_app();
    let layer = use_element_ref();
    // It breathes until it has faded out. Without that the fade starts with a jump when the breath is at its low.
    let mut fading_out = use_signal(|| false);
    let mut was_working = use_hook(|| CopyValue::new(working));
    if *was_working.peek() != working {
        was_working.set(working);
        fading_out.set(!working);
    }
    use_effect_on(fading_out(), move |fades| {
        fades.then(|| Timeout::new(DESIGNER_FADE_OUT_MS, move || fading_out.set(false)))
    });
    let breathes = working || fading_out();
    // Also when Animations is turned on: while it was off there was no breath to put in step.
    let animations_enabled =
        use_store(app.configs.store(), |state| state.config.animations_enabled);
    use_effect_on((breathes, animations_enabled), {
        let layer = layer.clone();
        move |(breathes, _)| {
            if let Some(layer) = layer.get().filter(|_| *breathes) {
                anchor_breath(&layer);
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| layer.keep(&event),
            "aria-hidden": "true",
            class,
            "data-working": working.to_string(),
            "data-breathes": breathes.then_some("true"),
            "data-testid": test_id,
        }
    }
}

/// The edge around the canvas. The lower layer shows only where the canvas is light, and makes the line thicker
/// there. Its blend reads what is behind it in its own stacking context, so this stands beside the canvas and never
/// in a box of its own that is faded or moved.
#[component]
pub fn DesignerEdge(working: bool) -> Element {
    rsx! {
        SignLayer {
            working,
            class: "kng-designer-sign kng-designer-edge kng-designer-edge-over-light z-10",
            test_id: "artifacts-designer-edge-over-light",
        }
        SignLayer {
            working,
            class: "kng-designer-sign kng-designer-edge z-10",
            test_id: "artifacts-designer-edge",
        }
    }
}

/// The canvas's dots in the accent color, over its gray ones. It takes the `background-position` of its parent, so
/// it moves with them.
#[component]
pub fn DesignerDots(working: bool) -> Element {
    rsx! {
        SignLayer {
            working,
            class: "kng-designer-sign kng-designer-dots -z-[1]",
            test_id: "artifacts-designer-dots",
        }
    }
}
