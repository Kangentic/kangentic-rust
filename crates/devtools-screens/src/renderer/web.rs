//! The real page behind the lag recorder. No decisions in here.

use js_sys::{Array, Function, JSON, Object, Reflect};
use kangentic_ui_common::page;
use wasm_bindgen::prelude::*;
use web_sys::{PerformanceObserver, PerformanceObserverEntryList};

use super::lag_recorder::{Held, LagPage, LongAnimationFrameTiming};

const LONG_FRAME: &str = "long-animation-frame";

/// The page this program runs in. A test has none, and then every call is a quiet one.
pub struct WebPage;

struct Interval {
    id: i32,
    _call: Closure<dyn FnMut()>,
}

impl Drop for Interval {
    fn drop(&mut self) {
        if let Some(window) = page::window() {
            window.clear_interval_with_handle(self.id);
        }
    }
}

struct Observed {
    observer: PerformanceObserver,
    _seen: Closure<dyn FnMut(PerformanceObserverEntryList)>,
}

impl Drop for Observed {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// `PerformanceObserver.supportedEntryTypes` has the long frames.
fn tells_of_long_frames(window: &web_sys::Window) -> bool {
    let observer = Reflect::get(window, &"PerformanceObserver".into());
    let types = observer.and_then(|observer| Reflect::get(&observer, &"supportedEntryTypes".into()));
    types.is_ok_and(|types| Array::is_array(&types) && Array::from(&types).includes(&LONG_FRAME.into(), 0))
}

fn read_entries(entries: &Array) -> Vec<LongAnimationFrameTiming> {
    let text = JSON::stringify(entries).ok().and_then(|text| text.as_string());
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl LagPage for WebPage {
    fn elapsed(&self) -> f64 {
        page::now()
    }

    fn time_origin(&self) -> f64 {
        let performance = page::window().and_then(|window| window.performance());
        performance.map_or(0.0, |performance| performance.time_origin())
    }

    fn now(&self) -> f64 {
        page::window().map_or(0.0, |_| js_sys::Date::now())
    }

    fn is_hidden(&self) -> bool {
        page::document().is_some_and(|document| document.hidden())
    }

    fn every(&self, milliseconds: i32, call: Box<dyn FnMut()>) -> Option<Held> {
        let window = page::window()?;
        let call = Closure::wrap(call);
        let function: &Function = call.as_ref().unchecked_ref();
        let id = window
            .set_interval_with_callback_and_timeout_and_arguments_0(function, milliseconds)
            .ok()?;
        Some(Box::new(Interval { id, _call: call }))
    }

    fn observe_long_frames(
        &self,
        buffered: bool,
        mut seen: Box<dyn FnMut(Vec<LongAnimationFrameTiming>)>,
    ) -> Option<Held> {
        let window = page::window()?;
        if !tells_of_long_frames(&window) {
            return None;
        }
        let seen = Closure::<dyn FnMut(PerformanceObserverEntryList)>::new(
            move |list: PerformanceObserverEntryList| seen(read_entries(&list.get_entries())),
        );
        let observer = PerformanceObserver::new(seen.as_ref().unchecked_ref()).ok()?;
        // `web-sys` knows the options without `type`.
        let options = Object::new();
        Reflect::set(&options, &"type".into(), &LONG_FRAME.into()).ok()?;
        Reflect::set(&options, &"buffered".into(), &buffered.into()).ok()?;
        observer.observe(options.unchecked_ref());
        Some(Box::new(Observed {
            observer,
            _seen: seen,
        }))
    }
}
