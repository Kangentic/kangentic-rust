//! What the terminal hooks ask of one element of the page.

use kangentic_ui_stores::Subscription;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::{Closure, JsValue, wasm_bindgen};
use web_sys::{HtmlElement, ResizeObserver, ResizeObserverEntry};

/// An element whose size counts. Two are equal when they are the same one.
pub trait SizedElement: Clone + PartialEq + 'static {
    /// Whether it takes any room: `offsetWidth` and `offsetHeight`. One that is not shown takes none.
    fn has_room(&self) -> bool;
    /// Its height on the screen.
    fn height(&self) -> f64;
    /// Calls `run` with the height of its content once at the start and each time its size is another one, until
    /// what comes back is dropped. `run` can drop it.
    fn on_resize(&self, run: Box<dyn Fn(f64)>) -> Subscription;
    /// Calls `run` once when the change of its height that is moving now is over, finished or not. False when
    /// none moves, and then `run` is never called.
    fn after_height_transition(&self, run: Box<dyn FnOnce()>) -> bool;
}

#[wasm_bindgen]
extern "C" {
    /// `Element.getAnimations`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, js_name = getAnimations)]
    fn animations(this: &Animated) -> Vec<Moving>;

    type Moving;
    /// Only a transition has one.
    #[wasm_bindgen(method, getter, js_name = transitionProperty)]
    fn transition_property(this: &Moving) -> Option<String>;
    #[wasm_bindgen(method, getter)]
    fn finished(this: &Moving) -> Finished;

    type Finished;
    #[wasm_bindgen(method, js_name = then)]
    fn settle(this: &Finished, finished: &JsValue, cancelled: &JsValue);
}

impl SizedElement for HtmlElement {
    fn has_room(&self) -> bool {
        self.offset_width() > 0 && self.offset_height() > 0
    }

    fn height(&self) -> f64 {
        self.get_bounding_client_rect().height()
    }

    fn on_resize(&self, run: Box<dyn Fn(f64)>) -> Subscription {
        let resized = Closure::<dyn Fn(Vec<ResizeObserverEntry>)>::new(move |entries| {
            let entries: Vec<ResizeObserverEntry> = entries;
            if let Some(entry) = entries.last() {
                run(entry.content_rect().height());
            }
        });
        // Fails only for a callback that is not a function.
        let Ok(observer) = ResizeObserver::new(resized.as_ref().unchecked_ref()) else {
            return Subscription::new(|| ());
        };
        observer.observe(self);
        Subscription::new(move || {
            observer.disconnect();
            drop(resized);
        })
    }

    fn after_height_transition(&self, run: Box<dyn FnOnce()>) -> bool {
        let animations = self.unchecked_ref::<Animated>().animations();
        let is_height = |moving: &Moving| moving.transition_property().as_deref() == Some("height");
        let Some(moving) = animations.into_iter().find(is_height) else {
            return false;
        };
        // One of the two ways out is taken, and the callback is gone after it.
        let over = Closure::once_into_js(run);
        moving.finished().settle(&over, &over);
        true
    }
}
