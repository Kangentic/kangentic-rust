//! Holds a spinner back until the wait is long enough to need one.

use dioxus::core::use_hook;
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_stores_board::Subscription;

use crate::frame::use_frame;

/// Whether the spinner shows now. One that follows another without a gap shows at once.
#[must_use]
pub fn use_spinner_wait() -> bool {
    let frame = use_frame();
    let waited = use_hook(|| {
        let waited = Live::<bool>::default();
        let remaining_ms = frame.memory.spinner_waits.remaining_ms(frame.timers.now());
        waited.set(|waited| waited.0 = remaining_ms <= 0.0);
        waited
    });
    let ends_wait = waited.clone();
    use_effect_with((), move |()| {
        let remaining_ms = frame.memory.spinner_waits.begin(frame.timers.now());
        let timer = frame.later(remaining_ms, move || {
            ends_wait.set(|waited| waited.0 = true);
        });
        Some(Subscription::new(move || {
            drop(timer);
            frame.memory.spinner_waits.end(frame.timers.now());
        }))
    });
    use_live(&waited)
}
