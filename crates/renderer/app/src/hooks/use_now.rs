//! The time, for what counts it on screen.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::use_hook;
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_stores_board::Subscription;

use crate::frame::{Frame, use_frame};

/// The time in milliseconds since 1970, and again every `interval_ms` while `enabled`. With `enabled` off it stays
/// at the last time it gave.
#[must_use]
pub fn use_now(interval_ms: u32, enabled: bool) -> i64 {
    let frame = use_frame();
    let now = use_hook(|| {
        let now = Live::<i64>::default();
        now.set(|now| now.0 = frame.host.now());
        now
    });
    let follows = now.clone();
    use_effect_with((interval_ms, enabled), move |(interval_ms, enabled)| {
        enabled.then(|| {
            every(&frame.clone(), f64::from(*interval_ms), move || {
                follows.set(|now| now.0 = frame.host.now());
            })
        })
    });
    use_live(&now)
}

/// Runs `run` again and again until what comes back is dropped: `setInterval`.
pub(crate) fn every(frame: &Frame, interval_ms: f64, run: impl Fn() + 'static) -> Subscription {
    let waits = Rc::new(RefCell::new(None));
    schedule(frame.clone(), interval_ms, Rc::new(run), &waits);
    Subscription::new(move || drop(waits.take()))
}

fn schedule(
    frame: Frame,
    interval_ms: f64,
    run: Rc<dyn Fn()>,
    waits: &Rc<RefCell<Option<Subscription>>>,
) {
    let again = Rc::downgrade(waits);
    let next = frame.clone().later(interval_ms, move || {
        let Some(waits) = again.upgrade() else {
            return;
        };
        schedule(frame, interval_ms, Rc::clone(&run), &waits);
        run();
    });
    let before = waits.replace(Some(next));
    drop(before);
}
