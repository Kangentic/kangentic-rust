//! Whether the person is changing the size of the window.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::use_hook;
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_stores_board::Subscription;

use crate::frame::use_frame;

/// What the original waits when a caller names no other time.
pub const RESIZE_SETTLE_MS: u32 = 200;

/// True from the first change of size until none came for `settle_ms`.
#[must_use]
pub fn use_window_resizing(settle_ms: u32) -> bool {
    let frame = use_frame();
    let resizing = use_hook(Live::<bool>::default);
    let follows = resizing.clone();
    use_effect_with(settle_ms, move |settle_ms| {
        let delay_ms = f64::from(*settle_ms);
        let settles = Rc::new(RefCell::new(None::<Subscription>));
        let (timer, page) = (Rc::clone(&settles), Rc::clone(&frame.page));
        let listener = page.on_resize(Box::new(move || {
            follows.set(|resizing| resizing.0 = true);
            let before = timer.take();
            drop(before);
            let ends = follows.clone();
            let next = frame.later(delay_ms, move || {
                ends.set(|resizing| resizing.0 = false);
            });
            timer.replace(Some(next));
        }));
        Some(Subscription::new(move || {
            drop(listener);
            drop(settles.take());
        }))
    });
    use_live(&resizing)
}
