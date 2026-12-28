//! Asks every terminal to take the size of its pane, once for all who ask at the same moment.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_utils_text::page::Microtasks;

use super::manager_resize_gate::{GatePage, ManagerResizeGate};

struct Resizes {
    gate: ManagerResizeGate,
    page: Rc<dyn GatePage>,
    microtasks: Rc<dyn Microtasks>,
    is_scheduled: Cell<bool>,
}

/// A clone is the same one.
#[derive(Clone)]
pub struct WindowTerminalResizes(Rc<Resizes>);

impl WindowTerminalResizes {
    #[must_use]
    pub fn new(
        gate: ManagerResizeGate,
        page: Rc<dyn GatePage>,
        microtasks: Rc<dyn Microtasks>,
    ) -> Self {
        Self(Rc::new(Resizes {
            gate,
            page,
            microtasks,
            is_scheduled: Cell::new(false),
        }))
    }

    #[must_use]
    pub fn gate(&self) -> &ManagerResizeGate {
        &self.0.gate
    }

    /// `scheduleWindowTerminalResize`: after what runs now, or when the drag that holds the terminals ends.
    pub fn schedule(&self) {
        if self.0.gate.is_in_progress() {
            let later = self.clone();
            self.0.gate.defer_until_ends(move || later.schedule());
            return;
        }
        if self.0.is_scheduled.replace(true) {
            return;
        }
        let resizes = Rc::clone(&self.0);
        self.0.microtasks.queue_microtask(Box::new(move || {
            resizes.is_scheduled.set(false);
            resizes.page.resize_terminals();
        }));
    }
}
