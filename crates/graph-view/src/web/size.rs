//! How large an element is.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{Element, ResizeObserver, ResizeObserverEntry};

/// Hears each new size of an element until it is dropped, and the first one right away.
pub struct SizeListener {
    observer: ResizeObserver,
    _call: Closure<dyn Fn(js_sys::Array)>,
}

impl SizeListener {
    /// `resized` gets the width and the height inside the padding, as exact as the browser has them. The computed style
    /// rounds them.
    pub fn new(element: &Element, resized: impl Fn(f64, f64) + 'static) -> Option<Self> {
        let call = Closure::<dyn Fn(js_sys::Array)>::new(move |entries: js_sys::Array| {
            if let Ok(entry) = entries.get(0).dyn_into::<ResizeObserverEntry>() {
                let content = entry.content_rect();
                resized(content.width(), content.height());
            }
        });
        let observer = ResizeObserver::new(call.as_ref().unchecked_ref()).ok()?;
        observer.observe(element);
        Some(Self {
            observer,
            _call: call,
        })
    }
}

impl Drop for SizeListener {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}
