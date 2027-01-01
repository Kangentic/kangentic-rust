//! Whether the Hotkeys tab waits for a new shortcut, when no other shortcut may act on the keys.

use std::cell::Cell;

#[derive(Debug, Default)]
pub struct RebindCapture(Cell<bool>);

page_wide!(RebindCapture);

impl RebindCapture {
    pub fn set_active(&self, is_active: bool) {
        self.0.set(is_active);
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.0.get()
    }
}
