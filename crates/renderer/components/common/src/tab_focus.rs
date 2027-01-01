//! The window's one answer to "did the Tab key move the focus here?".

pub mod focus_origin;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::tab_focus::focus_origin::TabFocus;
use dioxus::prelude::*;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use wasm_bindgen::JsCast;

use crate::page::{self, Listener, Timeout};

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
    let focus = Rc::new(TabFocus::new(Rc::new(PageTimers::default())));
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

/// The page's own timers. It holds the ones that have not run, so one that is stopped is let go.
#[derive(Default)]
pub struct PageTimers {
    waiting: Rc<RefCell<HashMap<TimerId, Timeout>>>,
}

impl Timers for PageTimers {
    fn now(&self) -> f64 {
        page::now()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        #[expect(clippy::cast_possible_truncation, reason = "the browser takes 32 bits")]
        let delay_ms = delay_ms as i32;
        let own_id = Rc::new(Cell::new(0));
        let timer = Timeout::new(delay_ms, {
            let (waiting, own_id) = (Rc::clone(&self.waiting), Rc::clone(&own_id));
            move || {
                // Out of the list first: `run` may start or stop a timer.
                let _done = waiting.borrow_mut().remove(&own_id.get());
                run();
            }
        });
        // There is none without a page.
        let Some(timer) = timer else {
            return 0;
        };
        own_id.set(timer.id());
        self.waiting.borrow_mut().insert(timer.id(), timer);
        own_id.get()
    }

    fn clear_timeout(&self, timer: TimerId) {
        let _stopped = self.waiting.borrow_mut().remove(&timer);
    }
}
