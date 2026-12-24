//! How the user learns that an agent waits: notices of the system, and the count on the app's icon.

pub mod app_badge;
pub mod app_badge_display;
pub mod badge_overlay_image;
pub mod design_agent_hold;
pub mod desktop_notifier;

use std::cell::Cell;
use std::rc::Rc;

use crate::app::Background;

/// `setImmediate`, for work that is asked for again before it has run.
#[derive(Default)]
struct Soon {
    asked: Cell<u64>,
    is_waiting: Cell<bool>,
}

impl Soon {
    /// Runs `work` once the caller has returned, unless it waits already.
    fn ask(self: &Rc<Self>, background: &dyn Background, work: impl FnOnce() + 'static) {
        if self.is_waiting.replace(true) {
            return;
        }
        let soon = self.clone();
        let number = self.asked.get();
        background.spawn(Box::pin(async move {
            if soon.is_waiting.get() && soon.asked.get() == number {
                soon.is_waiting.set(false);
                soon.asked.set(number + 1);
                work();
            }
        }));
    }

    /// `clearImmediate`
    fn call_off(&self) {
        self.is_waiting.set(false);
        self.asked.set(self.asked.get() + 1);
    }
}
