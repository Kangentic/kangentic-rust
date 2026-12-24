//! The window's one answer to "did the Tab key move the focus here?".

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_helpers_text::page::{TimerId, Timers};
use kangentic_ui_helpers_text::tab_focus::TabFocus;
use wasm_bindgen::JsCast;

use crate::page::{self, Listener};

struct Tracker {
    focus: Rc<TabFocus>,
    _listeners: Vec<Listener>,
}

static TRACKER: GlobalSignal<Option<Tracker>> = Signal::global(|| None);

/// Starts to listen when the first component asks, and goes on for as long as the window is there.
pub fn use_tab_focus() -> Rc<TabFocus> {
    use_hook(tab_focus)
}

/// [`use_tab_focus`] outside a component's body.
#[must_use]
pub fn tab_focus() -> Rc<TabFocus> {
    if let Some(tracker) = TRACKER.peek().as_ref() {
        return Rc::clone(&tracker.focus);
    }
    let focus = Rc::new(TabFocus::new(Rc::new(PageTimers)));
    let mut listeners = Vec::new();
    if let Some(window) = page::window() {
        listeners.push(Listener::capture(&window, "keydown", {
            let focus = Rc::clone(&focus);
            move |event| {
                if let Some(event) = event.dyn_ref::<web_sys::KeyboardEvent>() {
                    focus.key_down(&event.key());
                }
            }
        }));
        listeners.push(Listener::capture(&window, "pointerdown", {
            let focus = Rc::clone(&focus);
            move |_| focus.pointer_down()
        }));
    }
    *TRACKER.write() = Some(Tracker {
        focus: Rc::clone(&focus),
        _listeners: listeners,
    });
    focus
}

/// The page's own timers.
pub struct PageTimers;

impl Timers for PageTimers {
    fn now(&self) -> f64 {
        page::now()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        page::set_timeout(delay_ms, run)
    }

    fn clear_timeout(&self, timer: TimerId) {
        page::clear_timeout(timer);
    }
}
