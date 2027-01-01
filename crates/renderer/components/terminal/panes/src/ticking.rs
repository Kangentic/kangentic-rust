//! `setInterval` for as long as a component is drawn.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::terminals_page::use_terminals_page;

/// A timer that starts itself again. Dropping it stops it.
#[must_use = "dropping it stops it"]
pub(crate) struct Interval(#[expect(dead_code, reason = "it runs as long as it is held")] Rc<Next>);

type Next = RefCell<Option<Timeout>>;

impl Interval {
    /// Calls `call` every `milliseconds`.
    pub fn new(milliseconds: i32, call: impl Fn() + 'static) -> Self {
        let next = Rc::default();
        run_again(&next, milliseconds, Rc::new(call));
        Self(next)
    }
}

fn run_again(next: &Rc<Next>, milliseconds: i32, call: Rc<dyn Fn()>) {
    let weak = Rc::downgrade(next);
    let timer = Timeout::new(milliseconds, move || {
        if let Some(next) = weak.upgrade() {
            // It runs now, so it cannot be dropped before the end.
            let ran = next.take();
            run_again(&next, milliseconds, Rc::clone(&call));
            call();
            drop(ran);
        }
    });
    next.replace(timer);
}

/// The time now, with the zone and the language of the window. The component is drawn again every `milliseconds`.
pub(crate) fn use_local_time_every(milliseconds: i32) -> LocalTime {
    let page = use_terminals_page();
    let others = page.others.clone();
    let now = use_signal(|| others.local_time().now);
    use_effect_on((), {
        let others = others.clone();
        move |()| {
            Interval::new(milliseconds, move || {
                let mut now = now;
                now.set(others.local_time().now);
            })
        }
    });
    LocalTime {
        now: now(),
        ..others.local_time()
    }
}
