//! Whether the focus that comes now was moved by the Tab key.
//!
//! The page hands every key press and pointer press of the window to [`TabFocus`], in the capture phase.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_utils_text::page::Timers;

pub struct TabFocus {
    timers: Rc<dyn Timers>,
    is_tab_down: Rc<Cell<bool>>,
}

impl TabFocus {
    /// The page has one of these.
    #[must_use]
    pub fn new(timers: Rc<dyn Timers>) -> Self {
        Self {
            timers,
            is_tab_down: Rc::default(),
        }
    }

    /// The browser moves the focus right after the press, so it counts until the next turn.
    pub fn key_down(&self, key: &str) {
        self.is_tab_down.set(key == "Tab");
        if key == "Tab" {
            let is_tab_down = Rc::clone(&self.is_tab_down);
            self.timers
                .set_timeout(0.0, Box::new(move || is_tab_down.set(false)));
        }
    }

    pub fn pointer_down(&self) {
        self.is_tab_down.set(false);
    }

    #[must_use]
    pub fn focus_came_from_tab(&self) -> bool {
        self.is_tab_down.get()
    }
}
