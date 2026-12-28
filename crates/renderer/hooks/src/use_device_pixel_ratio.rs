//! How many pixels of the screen one pixel of the page is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::use_context;
use kangentic_ui_stores::Subscription;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::Closure;

use crate::reactive::use_followed;

/// The window's screen.
pub trait PixelRatioPage {
    /// `devicePixelRatio`
    fn device_pixel_ratio(&self) -> f64;
    /// Calls `run` when the answer to a media query changes, until what comes back is dropped. `run` can drop
    /// it. `None` where the page answers no queries.
    fn on_query_change(&self, query: &str, run: Box<dyn Fn()>) -> Option<Subscription>;
}

type Subscriber = (u64, Rc<dyn Fn()>);

struct Inner {
    page: Box<dyn PixelRatioPage>,
    subscribers: RefCell<Vec<Subscriber>>,
    next_id: Cell<u64>,
    /// The one query everybody shares. It matches one ratio and no other, so it changes when the window goes to
    /// another monitor or is zoomed.
    watch: RefCell<Option<Subscription>>,
}

/// The ratio of a window. The root makes one and gives it as a context. A clone is the same one.
#[derive(Clone)]
pub struct DevicePixelRatio(Rc<Inner>);

impl DevicePixelRatio {
    #[must_use]
    pub fn new(page: Box<dyn PixelRatioPage>) -> Self {
        Self(Rc::new(Inner {
            page,
            subscribers: RefCell::default(),
            next_id: Cell::new(0),
            watch: RefCell::default(),
        }))
    }

    /// The ratio of the page this runs in.
    #[must_use]
    pub fn of_browser() -> Self {
        Self::new(Box::new(BrowserPixelRatio))
    }

    #[must_use]
    pub fn get(&self) -> f64 {
        let ratio = self.0.page.device_pixel_ratio();
        // `||` of the original: neither 0 nor NaN is a ratio.
        if ratio == 0.0 || ratio.is_nan() {
            1.0
        } else {
            ratio
        }
    }

    fn watch(&self) {
        let watched = Rc::downgrade(&self.0);
        let left = Box::new(move || {
            if let Some(inner) = watched.upgrade() {
                Self(inner).left();
            }
        });
        let query = format!("(resolution: {}dppx)", self.get());
        let watch = self.0.page.on_query_change(&query, left);
        self.0.watch.replace(watch);
    }

    fn stop_watching(&self) {
        let watch = self.0.watch.take();
        drop(watch);
    }

    /// The window left the ratio that was watched.
    fn left(&self) {
        self.stop_watching();
        self.watch();
        // One that comes while they are told is told too, and one that goes is not.
        let after = |last: Option<u64>| {
            let subscribers = self.0.subscribers.borrow();
            let mut rest = subscribers.iter().filter(|(id, _)| Some(*id) > last);
            rest.next().cloned()
        };
        let mut next = after(None);
        while let Some((id, notify)) = next {
            notify();
            next = after(Some(id));
        }
    }

    /// Calls `notify` when the ratio may be another, until what comes back is dropped.
    pub fn subscribe(&self, notify: Rc<dyn Fn()>) -> Subscription {
        let id = self.0.next_id.get();
        self.0.next_id.set(id + 1);
        let is_first = {
            let mut subscribers = self.0.subscribers.borrow_mut();
            subscribers.push((id, notify));
            subscribers.len() == 1
        };
        if is_first {
            self.watch();
        }
        let this = self.clone();
        Subscription::new(move || {
            let is_last = {
                let mut subscribers = this.0.subscribers.borrow_mut();
                subscribers.retain(|(known, _)| *known != id);
                subscribers.is_empty()
            };
            if is_last {
                this.stop_watching();
            }
        })
    }
}

/// The window's device pixel ratio, kept up to date: `useDevicePixelRatio`.
#[must_use]
pub fn use_device_pixel_ratio() -> f64 {
    let ratio = use_context::<DevicePixelRatio>();
    let read = ratio.clone();
    use_followed(|changed| vec![ratio.subscribe(changed)], move || read.get())
}

struct BrowserPixelRatio;

impl PixelRatioPage for BrowserPixelRatio {
    fn device_pixel_ratio(&self) -> f64 {
        web_sys::window().map_or(1.0, |window| window.device_pixel_ratio())
    }

    fn on_query_change(&self, query: &str, run: Box<dyn Fn()>) -> Option<Subscription> {
        let query = web_sys::window()?.match_media(query).ok()??;
        let changed = Closure::<dyn Fn()>::new(run);
        // Fails only for a handler that is not a function.
        let _ = query.add_event_listener_with_callback("change", changed.as_ref().unchecked_ref());
        Some(Subscription::new(move || {
            let _ = query
                .remove_event_listener_with_callback("change", changed.as_ref().unchecked_ref());
        }))
    }
}
